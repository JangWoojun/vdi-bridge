const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");
module.exports = function offline(tmp, trace) {
  const repo = path.join(tmp, "payments-api");
  fs.mkdirSync(repo);
  const run = (bin, args) =>
    execFileSync(bin, args, { cwd: repo, encoding: "utf8" }).trimEnd();
  const git = (...args) => run("git", args);
  git("init", "-qb", "main");
  const file = path.join(repo, "retry-policy.ini");
  fs.writeFileSync(file, "max_attempts = 3\n");
  git("add", ".");
  git("commit", "-qm", "시작 기준");
  const base = git("write-tree");
  const body = JSON.parse(
    Buffer.from(
      trace.apply.script.match(/FromBase64String\('([^']+)'\)/)[1],
      "base64",
    ),
  ).patch;
  const patch = path.join(tmp, "retry.patch");
  const bytes = Buffer.from(body, "base64");
  fs.writeFileSync(patch, bytes);
  git("apply", "--index", patch);
  const target = git("write-tree");
  git("reset", "--hard", "HEAD");
  const deps = path.resolve("src-tauri/target/debug/deps");
  const rlib = (name) =>
    path.join(
      deps,
      fs
        .readdirSync(deps)
        .find((f) => f.startsWith("lib" + name + "-") && f.endsWith(".rlib")),
    );
  const generator = path.join(tmp, "commands");
  run("rustc", [
    "--edition=2021",
    path.join(__dirname, "offline.rs"),
    "-L",
    "dependency=" + deps,
    "--extern",
    "serde=" + rlib("serde"),
    "--extern",
    "anyhow=" + rlib("anyhow"),
    "-o",
    generator,
  ]);
  const scripts = run(generator, [
    repo,
    patch,
    createHash("sha256").update(bytes).digest("hex"),
    base,
    target,
  ]).split("\0");
  const commands = {};
  for (const shell of ["zsh", "power_shell"]) {
    commands[shell] = {};
    for (const action of ["check", "apply", "review", "commit"])
      commands[shell][action] = scripts.shift();
  }
  const output = run("zsh", ["-c", commands.zsh.apply]);
  if (git("write-tree") !== target) throw Error("인덱스 검증 실패");
  const raw = Buffer.from(trace.apply.packet, "base64");
  const hash = createHash("sha256").update(raw).digest("hex");
  const envelope = {
    package: JSON.parse(
      trace.apply.output.slice(trace.apply.output.indexOf(" ") + 1),
    ).package_id,
    index: 0,
    count: 1,
    bytes: raw.length,
    chunk_sha256: hash,
    package_sha256: hash,
    data: trace.apply.packet,
  };
  return {
    commands,
    output,
    diff: bytes.toString(),
    repo,
    patch,
    code: "VDIBRIDGE/1 " + JSON.stringify(envelope),
  };
};
