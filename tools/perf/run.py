"""macOS release measurements. Run from the repository root with Cargo on PATH."""

from concurrent.futures import ThreadPoolExecutor
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import socket
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import uuid

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools/perf"
SUPPORT = Path.home() / "Library/Application Support"
BUNDLES = ROOT / "src-tauri/target/release/bundle/macos"


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def build(name, identifier, dist):
    cfg = {
        "productName": name,
        "identifier": identifier,
        "build": {"beforeBuildCommand": "", "frontendDist": str(dist)},
    }
    subprocess.run(
        [
            "npm",
            "run",
            "tauri",
            "--",
            "build",
            "--bundles",
            "app",
            "--config",
            json.dumps(cfg),
        ],
        check=True,
        cwd=ROOT,
    )
    return BUNDLES / (name + ".app")


def processes(pid):
    domain = output("launchctl", "print", f"pid/{pid}")
    helpers = re.findall(
        r"^\s+([1-9]\d*)\s+[-\d]+\s+com\.apple\.WebKit\.(WebContent|GPU|Networking)\.",
        domain,
        re.M,
    )
    assert {"WebContent", "Networking"} <= {name for _, name in helpers}, helpers
    return {pid: "main", **{int(p): name for p, name in helpers}}


def sample(pids):
    table = output("ps", "-p", ",".join(map(str, pids)), "-o", "pid=,rss=,time=")
    result = {}
    for line in table.splitlines():
        pid, rss, cpu = line.split()
        m, s = cpu.split(":")
        result[int(pid)] = (int(rss) / 1024, int(m) * 60 + float(s))
    assert set(result) == set(pids)
    return result


def idle(pid):
    names = processes(pid)
    begin = time.monotonic()
    readings = [sample(names)]
    for _ in range(15):
        time.sleep(1)
        readings.append(sample(names))
    elapsed = time.monotonic() - begin
    rows = {
        name: {
            "pid": p,
            "rss": statistics.median(r[p][0] for r in readings),
            "cpu": 100 * (readings[-1][p][1] - readings[0][p][1]) / elapsed,
        }
        for p, name in names.items()
    }
    return {
        "seconds": elapsed,
        "rows": rows,
        "sum_rss": statistics.median(sum(r[p][0] for p in names) for r in readings),
    }


def stop(pid):
    try:
        os.kill(pid, signal.SIGTERM)
    except ProcessLookupError:
        return
    for _ in range(200):
        time.sleep(0.03)
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return
    raise RuntimeError(f"Benchmark process {pid} did not exit")


def repo_fixture(work, data, peer):
    repo = work / "repo"
    repo.mkdir()

    def git(*args):
        subprocess.run(
            ["git", "-C", repo, *args],
            check=True,
            stdout=subprocess.DEVNULL,
            env={
                **os.environ,
                "GIT_CONFIG_GLOBAL": os.devnull,
                "GIT_CONFIG_NOSYSTEM": "1",
            },
        )

    git("init", "-q", "--template=")
    snapshot = {}
    for p in ("snapshots", "blobs"):
        (data / p).mkdir(exist_ok=True)
    for i in range(256):
        name = f"file-{i:03}.txt"
        text = "".join(
            f"file {i:03} / line {j:03} / original\n" for j in range(64)
        ).encode()
        (repo / name).write_bytes(text)
        h = hashlib.sha256(text).hexdigest()
        (data / "blobs" / h).write_bytes(text)
        snapshot[name] = {"sha256": h, "bytes": len(text), "mode": 0o100644}
    git("add", "--", ".")
    git(
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "fixture",
    )
    raw = json.dumps(snapshot, separators=(",", ":")).encode()
    baseline = hashlib.sha256(raw).hexdigest()
    (data / "snapshots" / baseline).write_bytes(raw)
    for p in sorted(repo.glob("*.txt"))[:128]:
        p.write_bytes(p.read_bytes().replace(b"original", b"modified"))
    with sqlite3.connect(data / "state.sqlite3") as db:
        db.execute(
            "INSERT INTO links(project,peer,root,authority,baseline) VALUES(?,?,?,?,?)",
            ("perf", peer, str(repo), "fixture", baseline),
        )
        # 앱이 실행 중이라 시작 시 마이그레이션이 돌지 않으므로 프로젝트별 설정도 직접 넣는다.
        profile = {"target_env": "app", "delivery_mode": "private", "relay_peer": None}
        db.execute(
            "INSERT INTO project_profiles(project,peer,profile) VALUES(?,?,?)",
            ("perf", peer, json.dumps(profile)),
        )
        db.executemany(
            "INSERT INTO history(package,status) VALUES(?,?)",
            [(str(uuid.uuid4()), "exported") for _ in range(2000)],
        )
    return repo


def free_address():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return "127.0.0.1:" + str(s.getsockname()[1])


def run(work, report, stack):
    mac = work / "mac"
    subprocess.run(["swiftc", TOOLS / "mac.swift", "-o", mac], check=True)
    subprocess.run(["npm", "run", "build"], cwd=ROOT, check=True)
    suffix = uuid.uuid4().hex[:10]

    def device(tag):
        identifier = f"com.vdibridge.perf-{suffix}-{tag}"
        data = SUPPORT / identifier
        data.mkdir(mode=0o700)
        stack.callback(shutil.rmtree, data)
        pub = output(mac, "key", data / "device.pk8")
        return identifier, data, pub

    a, b = device("a"), device("b")

    def bundle(name, identifier, dist):
        app = build("VDI Bridge Perf " + suffix + " " + name, identifier, dist)
        stack.callback(shutil.rmtree, app)
        return app

    def launch(app, *overrides):
        pid, window, ready = output(mac, "launch", app, *overrides).split()
        return int(pid), [float(window), float(ready)]

    def press(pid, label):
        # AppKit may briefly omit the web subtree while an active window is changing.
        deadline = time.monotonic() + 30
        while True:
            attempt = subprocess.run([mac, "press", str(pid), label])
            if attempt.returncode == 0:
                return
            if attempt.returncode != 2 or time.monotonic() >= deadline:
                attempt.check_returncode()
            time.sleep(0.2)

    def checkpoint():
        print("MEASUREMENT", json.dumps(report), flush=True)

    cold = BUNDLES / "VDI Bridge.app"
    subprocess.run(
        ["npm", "run", "tauri", "--", "build", "--bundles", "app"], cwd=ROOT, check=True
    )
    home = work / "home"
    cold_data = home / "Library/Application Support/com.vdibridge.desktop"
    cold_data.mkdir(parents=True, mode=0o700)
    output(mac, "key", cold_data / "device.pk8")
    report["startup"] = []
    for i in range(4):
        pid, times = launch(cold, home)
        try:
            assert (
                cold_data / "state.sqlite3"
            ).is_file(), "Unexpected app data directory"
            report["startup"].append(times)
            if i == 3:
                press(pid, "프로젝트")
                time.sleep(5)
                report["idle"] = idle(pid)
        finally:
            stop(pid)
    checkpoint()
    share = str(uuid.uuid4())
    addresses = [free_address(), free_address()]
    assert addresses[0] != addresses[1]
    # Config overlays share Cargo's binary output. Restore the normal release executable on exit.
    stack.callback(
        subprocess.run,
        ["npm", "run", "tauri", "--", "build", "--bundles", "app"],
        cwd=ROOT,
        check=True,
    )
    apps = []
    for i, (me, other) in enumerate([(a, b), (b, a)]):
        dist = work / ("dist" + str(i))
        shutil.copytree(ROOT / "dist", dist)
        cfg = {
            "peer": other[2],
            "share": share,
            "address": addresses[i],
            "other": addresses[1 - i],
            "pin": hashlib.sha256(
                bytes.fromhex("302a300506032b6570032100" + other[2])
            ).hexdigest(),
        }
        js = (TOOLS / "probe.js").read_text().replace("PERF_CONFIG", json.dumps(cfg), 1)
        (dist / "perf.js").write_text(js)
        html = dist / "index.html"
        html.write_text(
            html.read_text().replace("<head>", '<head><script src="/perf.js"></script>')
        )
        apps.append(bundle(str(i), me[0], dist))
    pids = []
    for app in apps:
        pid, _ = launch(app)
        pids.append(pid)
        stack.callback(stop, pid)

    def command(pid, name):
        press(pid, "Perf " + name)
        for _ in range(3600):
            r = subprocess.run(
                [mac, "read", str(pid), "RESULT "], text=True, capture_output=True
            )
            if r.returncode == 0:
                obj = json.loads(r.stdout.removeprefix("RESULT "))
                if obj["name"] == name:
                    if "error" in obj:
                        raise RuntimeError(obj)
                    return obj.get("data")
            time.sleep(0.1)
        raise TimeoutError(name)

    source = work / "share"
    source.mkdir()
    block = bytes(range(256)) * 4096
    for mib in [128, 512]:
        with (source / f"{mib}MiB.bin").open("wb") as f:
            for _ in range(mib):
                f.write(block)
    with sqlite3.connect(a[1] / "state.sqlite3") as db:
        db.execute("INSERT INTO shares VALUES(?,?)", (share, str(source)))
    repo = repo_fixture(work, b[1], a[2])
    report["status_ms"] = []
    for _ in range(3):
        start = time.perf_counter()
        records = subprocess.check_output(
            [
                "git",
                "-C",
                repo,
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
            ]
        )
        report["status_ms"].append((time.perf_counter() - start) * 1000)
        assert records.count(b"\0") == 128
    for p in pids:
        command(p, "Start")
    for p in pids:
        command(p, "Pair")
    report["stream"] = []
    for name, mib in [("Small", 128), ("Large", 512)]:
        baseline = sample(pids)
        picks = []
        done = threading.Event()

        def monitor():
            while not done.is_set():
                picks.append((time.monotonic(), sample(pids)))
                done.wait(0.025)

        with ThreadPoolExecutor(max_workers=1) as pool:
            sampling = pool.submit(monitor)
            try:
                stats = command(pids[1], name)
            finally:
                done.set()
                sampling.result()
        assert len(picks) >= 2
        for folder in [source, b[1] / "inbox"]:
            with (folder / f"{mib}MiB.bin").open("rb") as f:
                h = hashlib.file_digest(f, "sha256").hexdigest()
            if folder == source:
                expected = h
            else:
                assert h == expected
        report["stream"].append(
            dict(
                stats,
                mib=mib,
                samples=len(picks),
                base=[baseline[p][0] for p in pids],
                peak=[max(r[p][0] for _, r in picks) for p in pids],
                sha256=h,
            )
        )
        checkpoint()
    report["git"] = command(pids[1], "Git")
    page = report["git"]
    assert (
        page["files"],
        page["changed"],
        page["diffPage"],
        page["nextDiffBytes"],
        page["historyRows"],
    ) == (50, 128, 8192, 8192, 50)
    checkpoint()


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Usage: python3 tools/perf/run.py OUTPUT.json")
    report = {}
    try:
        with tempfile.TemporaryDirectory(
            prefix="vdibridge-perf-"
        ) as tmp, contextlib.ExitStack() as stack:
            run(Path(tmp).resolve(), report, stack)
    finally:
        Path(sys.argv[1]).write_text(json.dumps(report, indent=2) + "\n")
