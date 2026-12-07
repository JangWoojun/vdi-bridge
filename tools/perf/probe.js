// Only embedded in disposable benchmark bundles by run.py. The shipping dist is never edited.
const config = PERF_CONFIG;
const events = [];
let commits = 0;
window.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
  supportsFiber: true,
  inject() {
    return 1;
  },
  onCommitFiberRoot() {
    commits++;
  },
  onCommitFiberUnmount() {},
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const now = () => performance.now();
const invoke = (command, request) =>
  window.__TAURI_INTERNALS__.invoke(command, { request });
const net = (op, fields = {}) => invoke("network", { op, ...fields });
const action = (op, fields = {}) => invoke("operation", { op, ...fields });
const button = (label) =>
  [...document.querySelectorAll("#root button")].find(
    (b) => b.textContent.trim() === label && !b.matches(":disabled"),
  );
async function until(check) {
  const t = now();
  while (now() - t < 120000) {
    const v = check();
    if (v) return v;
    const e = document.querySelector("#root [role=alert]");
    if (e) throw Error(e.textContent);
    await sleep(12);
  }
  throw Error("wait timed out: " + String(check));
}
async function click(label) {
  (await until(() => button(label))).click();
  await until(() => !document.querySelector("#root fieldset:disabled"));
}
async function painted() {
  await new Promise((resolve) =>
    requestAnimationFrame(() => requestAnimationFrame(resolve)),
  );
}
async function gitProfile() {
  await click("프로젝트");
  await until(() => button("목록 읽기"));
  const link = { project: "perf", peer: config.peer };
  const start = now();
  const files = await action("paths", { ...link, offset: 0 });
  const scan = now() - start;
  const t = now();
  await click("목록 읽기");
  await until(() => document.querySelectorAll(".path code").length === 50);
  await painted();
  const filePaint = now() - t;
  const ex = now();
  const id = await action("export", {
    spec: {
      ...link,
      range: "working_tree",
      kind: "patch",
      from: "",
      to: "",
      selection: { include: [], exclude: [], new_files: [] },
    },
  });
  const exportMs = now() - ex;
  const detailStart = now(),
    page = await action("detail", { id, page: 0 }),
    detail = now() - detailStart;
  await click("받은 항목");
  const row = await until(() =>
    [...document.querySelectorAll(".row")].find(
      (b) => b.textContent.includes(id) && !b.matches(":disabled"),
    ),
  );
  const display = now();
  row.click();
  await until(() =>
    [...document.querySelectorAll("article pre")].some(
      (p) => p.textContent === page.diff,
    ),
  );
  const domMs = now() - display;
  await painted();
  const displayMs = now() - display;
  const firstDiff = document.querySelector("article pre.diff");
  if (!firstDiff || firstDiff.textContent !== page.diff)
    throw Error("diff page mismatch");
  await click("다음 페이지");
  const nextDiff = await until(() => {
    const pre = document.querySelector("article pre.diff");
    return pre && pre.textContent !== page.diff && pre;
  });
  const nextDiffBytes = new TextEncoder().encode(nextDiff.textContent).length;
  await click("이력");
  await until(() => document.querySelectorAll(".row").length === 50);
  const first = document.querySelector(".row").textContent;
  await click("다음");
  await until(() => document.querySelector(".row")?.textContent !== first);
  return {
    scan,
    filePaint,
    exportMs,
    detail,
    domMs,
    displayMs,
    wire: page.wire_bytes,
    bytes: page.bytes,
    files: files.length,
    changed: page.count,
    diffPage: new TextEncoder().encode(page.diff).length,
    nextDiffBytes,
    historyRows: document.querySelectorAll(".row").length,
  };
}
async function transfer(mib) {
  await click("파일 공유");
  await until(() => button("파일 선택"));
  await sleep(350);
  const name = mib + "MiB.bin",
    stats = { batches: 0, progressOnly: 0 };
  const observer = new MutationObserver((records) => {
    stats.batches++;
    if (
      records.every(
        (r) =>
          r.target.parentElement?.closest("progress,small") ||
          r.target.nodeName === "PROGRESS",
      )
    )
      stats.progressOnly++;
  });
  observer.observe(document.querySelector("#root"), {
    subtree: true,
    attributes: true,
    childList: true,
    characterData: true,
  });
  const initialCommits = commits,
    t = now();
  const id = await net("download", {
    peer: config.peer,
    share: config.share,
    path: name,
    policy: "rename",
  });
  await until(() =>
    [...document.querySelectorAll(".transfer")].some(
      (row) =>
        row.querySelector("strong")?.textContent.includes(name) &&
        row.dataset.direction === "in" &&
        row.dataset.status === "complete",
    ),
  );
  const ms = now() - t;
  observer.disconnect();
  return {
    ms,
    commits: commits - initialCommits,
    ...stats,
    eventMs: events.filter((e) => e.id === id).map((e) => e.time - t),
  };
}
addEventListener("DOMContentLoaded", async () => {
  const api = window.__TAURI_INTERNALS__;
  await api.invoke("plugin:event|listen", {
    event: "network-update",
    target: { kind: "Any" },
    handler: api.transformCallback(({ payload }) => {
      if (typeof payload.done === "number")
        events.push({ id: payload.id, time: now() });
    }),
  });
  const result = document.createElement("p");
  document.body.prepend(result);
  for (const [name, fn] of Object.entries({
    Start: () => net("start", { address: config.address }),
    Pair: () =>
      net("pair", {
        address: config.other,
        device: config.peer,
        fingerprint: config.pin,
      }),
    Git: gitProfile,
    Small: () => transfer(128),
    Large: () => transfer(512),
  })) {
    const b = document.createElement("button");
    b.textContent = "Perf " + name;
    b.onclick = async () => {
      result.textContent = "";
      try {
        const data = await fn();
        result.textContent = "RESULT " + JSON.stringify({ name, data });
      } catch (e) {
        result.textContent =
          "RESULT " + JSON.stringify({ name, error: String(e) });
      }
    };
    document.body.prepend(b);
  }
});
