// 개발 서버에서만 여는 화면 확인용 하네스다. Tauri IPC를 모의 데이터로 바꿔 실제 src/ 화면을 그린다.
// 사용 예: npm run dev 후 http://127.0.0.1:1420/tools/screens/index.html?role=relay
// 쿼리: role=relay(전달 역할), fresh(연결 전 첫 실행), mode=clipboard|file|private(payments-api 전달 방법), env=app(payments-api 상대 환경), slow(응답 1.5초 지연)
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";

const hex = (seed: string) => {
  let h = 2166136261,
    out = "";
  while (out.length < 64) {
    for (const c of seed + out.length) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
    out += (h >>> 0).toString(16).padStart(8, "0");
  }
  return out.slice(0, 64);
};
const q = new URLSearchParams(location.search);
const fresh = q.has("fresh");
let role = q.get("role") === "relay" ? "relay" : "work";
const windows = q.get("device") === "vdi";
const ME = hex(windows ? "vdi" : "mac"),
  VDI = hex(windows ? "mac" : "vdi"),
  HOST = hex("host");
const ids = [
  "3f2b8c1e-7a4d-4e9b-9c2f-1d5e8a7b6c40",
  "8d41c2a0-5b7e-4f13-a8d6-2c9e0f4b7a15",
  "c07e9b52-1f3a-4d86-b2e4-7a5c9d1e3f68",
  "51a6d3f8-9c2b-4e70-8f15-b3e7a0c2d941",
  "e9b0472c-6d1f-4a3e-9b58-0c7d2e4f6a83",
  "2a7f5e19-c4b8-4d02-a6e3-f1b9d7c05e24",
  "b6c83d0a-2e5f-4719-8c4a-9d0e3f5b1c72",
  "74e1a9c5-0b3d-4f8e-b2a7-6c5d9e1f0a36",
  "9a3c6e21-4f5b-4d7a-8e0c-2b1f7d9a5c63",
];
const AT = Date.UTC(2026, 11, 7, 1, 20) / 1000;
const diff = `diff --git a/docs/legacy-retry.md b/docs/legacy-retry.md
deleted file mode 100644
index 7b5d3f1e9c7a5b3d1f9e7c5a3b1d9f7e5c3a1b9d..0000000000000000000000000000000000000000
--- a/docs/legacy-retry.md
+++ /dev/null
@@ -1,4 +0,0 @@
-# 이전 재시도 정책
-
-선형 재시도는 2026년 11월에 폐기했다.
-새 정책은 src/billing/retry.ts를 참고한다.
diff --git a/src/billing/retry.test.ts b/src/billing/retry.test.ts
new file mode 100644
index 0000000000000000000000000000000000000000..c4e2a0b8d6f4e2c0a8b6d4f2e0c8a6b4d2f0e8c6
--- /dev/null
+++ b/src/billing/retry.test.ts
@@ -0,0 +1,13 @@
+import { describe, expect, it } from "vitest";
+import { nextDelay, shouldRetry } from "./retry";
+
+const policy = { maxAttempts: 4, baseDelayMs: 500 };
+
+describe("nextDelay", () => {
+  it("doubles the delay on each attempt", () => {
+    expect(nextDelay(3, policy)).toBe(2000);
+  });
+});
+it("retries rate-limited responses", () => {
+  expect(shouldRetry(429, 1, policy)).toBe(true);
+});
diff --git a/src/billing/retry.ts b/src/billing/retry.ts
index 5d1e8a3b9c0f2e47a6b1d8c3e5f7a9b0c2d4e6f8..9a7c5e3b1d0f8e6c4a2b9d7f5e3c1a0b8d6f4e2c 100644
--- a/src/billing/retry.ts
+++ b/src/billing/retry.ts
@@ -12,14 +12,22 @@ export interface RetryPolicy {
   maxAttempts: number;
   baseDelayMs: number;
 }

-export function nextDelay(attempt: number, policy: RetryPolicy) {
-  return policy.baseDelayMs * attempt;
+// 재시도 간격은 두 배씩 늘리고 상한을 둔다.
+export function nextDelay(attempt: number, policy: RetryPolicy): number {
+  const delay = policy.baseDelayMs * 2 ** (attempt - 1);
+  return Math.min(delay, MAX_DELAY_MS);
 }

 export function shouldRetry(status: number, attempt: number, policy: RetryPolicy) {
-  return attempt < policy.maxAttempts && status >= 500;
+  if (attempt >= policy.maxAttempts) return false;
+  return status === 429 || status >= 500;
 }
+
+const MAX_DELAY_MS = 30_000;
`;
const blob = (seed: string, bytes: number) => ({ sha256: hex(seed), mode: 33188, bytes });
const files = [
  { path: "docs/legacy-retry.md", before: blob("doc", 412), after: null },
  { path: "src/billing/retry.test.ts", before: null, after: blob("test", 486) },
  { path: "src/billing/retry.ts", before: blob("r0", 1204), after: blob("r1", 1388) },
];
const root = windows ? "C:/work/payments-api" : "/Users/dev/work/payments-api";
const appData = windows ? "C:/Users/dev/AppData/Roaming/com.vdibridge.desktop" : "/Users/dev/Library/Application Support/com.vdibridge.desktop";
const base = {
  project: "payments-api",
  scope: "full",
  range: "since_sync",
  kind: "patch",
  base: hex("base"),
  target: hex("target"),
  payload_sha256: hex("payload"),
  bytes: new TextEncoder().encode(diff).length,
  wire_bytes: 6184,
  max_bytes: 64 << 20,
  files,
  count: files.length,
  diff,
  root: null as string | null,
  upstream: null as string | null,
  branch: null as string | null,
  patch: null as string | null,
  ack: null as string | null,
  receipt: null as { package: string } | null,
};
const incoming = { sender: VDI, recipient: ME, root, branch: "refs/heads/main", upstream: "origin / refs/heads/main" };
const details: Record<string, typeof base & Record<string, unknown>> = {
  [ids[0]]: { ...base, ...incoming, id: ids[0], status: "received", created: AT },
  [ids[1]]: {
    ...base,
    id: ids[1],
    sender: ME,
    recipient: VDI,
    status: "exported",
    created: AT - 900,
    terminal: { imported: false, peer: VDI, base: hex("tree-base").slice(0, 40), target: hex("tree-target").slice(0, 40) },
  },
  [ids[2]]: {
    ...base,
    id: ids[2],
    kind: "receipt",
    sender: VDI,
    recipient: ME,
    status: "received",
    created: AT - 2400,
    files: [],
    count: 0,
    diff: "",
    receipt: { package: ids[5] },
  },
  [ids[3]]: { ...base, ...incoming, id: ids[3], status: "failed", created: AT - 5400, scope: "partial", range: "staged" },
  [ids[4]]: {
    ...base,
    ...incoming,
    id: ids[4],
    status: "conflict_files_created",
    created: AT - 7200,
    patch: `${appData}/patches/${ids[4]}.patch`,
  },
  [ids[5]]: { ...base, id: ids[5], sender: ME, recipient: VDI, status: "waiting", created: AT - 86400 },
  [ids[6]]: { ...base, id: ids[6], sender: ME, recipient: VDI, status: "synced", created: AT - 172800, range: "commit_range" },
  [ids[8]]: {
    ...base,
    id: ids[8],
    kind: "receipt",
    sender: ME,
    recipient: VDI,
    status: "receipt",
    created: AT + 60,
    files: [],
    count: 0,
    diff: "",
    receipt: { package: ids[0] },
  },
  [ids[7]]: {
    ...base,
    ...incoming,
    id: ids[7],
    kind: "files",
    status: "received",
    created: AT - 3600,
    diff: "",
    range: "working_tree",
  },
};
const inbox = ["onboarding-guide.pdf", "VDI Bridge_0.1.0_x64-setup.exe", "sample-db.sqlite", "screens/home.png", "screens/settings.png"];
const peers: [string, string][] = fresh ? [] : [
  [VDI, windows ? "dev-mac.tailnet.ts.net:47321" : q.has("demo")?"host-win11.tailnet.ts.net:47321":"vdi-win11.tailnet.ts.net:47321"],
  [HOST, "192.168.10.24:47321"],
];
const job = (id: string, peer: string, direction: string, status: string, first: string, count: number, extra = {}) => ({
  id,
  peer,
  direction,
  status,
  detail: "",
  first,
  count,
  skipped: 0,
  ...extra,
});
const info = {
  device: ME,
  fingerprint: hex("fingerprint"),
  excludes: [".env", "*.pem", "*.key", "node_modules"],
  listener: fresh ? null : "100.88.12.4:47321",
  vault: "vault",
  peers,
  jobs: fresh
    ? []
    : [
        job("job-in-1", VDI, "in", "pending", "build/VDI Bridge_0.1.0_x64-setup.exe", 1),
        job("job-out-2", VDI, "out", "active", "fixtures/sample-db.sqlite", 3),
        job("job-out-3", HOST, "out", "interrupted", "logs/2026-12-06.zip", 1, {
          detail: "상대 기기와 연결이 끊겼습니다.",
        }),
        job("job-in-4", VDI, "in", "complete", "docs/onboarding-guide.pdf", 2, { skipped: 1 }),
      ],
  shares: fresh ? [] : [["share-1", "/Users/dev/Shared/design-assets"]],
  selected: fresh ? [] : ["release-notes.pdf", "screens"],
  count: fresh ? 0 : 2,
  inbox: `${appData}/inbox`,
  days: 30,
  mib: 2048,
};
type Fixture = {
  target_env: string;
  delivery_mode: string;
  relay_peer: string | null;
  terminal: boolean;
  project: string;
  peer: string;
  root: string;
  authority: string;
  baseline: string;
};
const fixtures: Fixture[] = fresh
  ? []
  : [
      {
        target_env: q.get("env") === "app" ? "app" : "vdi_terminal",
        delivery_mode: q.get("mode") || "private",
        relay_peer: HOST,
        terminal: true,
        project: "payments-api",
        peer: VDI,
        root,
        authority: "사내 GitLab · payments/api",
        baseline: hex("baseline"),
      },
      {
        target_env: "app",
        delivery_mode: "clipboard",
        relay_peer: null,
        terminal: false,
        project: "admin-web",
        peer: VDI,
        root: "/Users/dev/work/admin-web",
        authority: "",
        baseline: hex("b2"),
      },
    ];
const links = () => (role === "relay" ? [] : fixtures);
const history: [string, string][] = [
  [ids[0], "received"],
  ["net:job-in-1", "사설망 패키지 수신"],
  [ids[1], "exported"],
  [ids[4], "conflict_files_created"],
  [ids[4], "applying"],
  ["net:job-out-3", "파일 전송 중단"],
  [ids[3], "failed"],
  [ids[6], "synced"],
  [ids[5], "waiting"],
  [ids[5], "delivered"],
  ["net:job-in-4", "파일 전송 완료"],
  ["net:" + HOST, "기기 페어링"],
  [ids[2], "received"],
];
const paths = [
  ".gitignore",
  "README.md",
  "docs/legacy-retry.md",
  "package.json",
  "src/billing/invoice.ts",
  "src/billing/retry.test.ts",
  "src/billing/retry.ts",
  "src/billing/webhook.ts",
  "src/db/migrations/0042_retry_log.sql",
  "src/db/pool.ts",
  "src/http/client.ts",
  "src/http/errors.ts",
  "src/index.ts",
  "tests/fixtures/invoice-ko.json",
  "tsconfig.json",
  "vitest.config.ts",
];
const command = (shell: string, action: string) =>
  shell === "zsh"
    ? `(
  set -eu
  repo='${root}'
  patch='${appData}/patches/${ids[0]}.patch'
  g() { command git -C "$repo" "$@"; }
  root=$(g rev-parse --show-toplevel)
  [[ "$root" -ef "$repo" ]] || exit 1
  branch=$(g symbolic-ref -q HEAD || g rev-parse --verify HEAD)
  [[ "$branch" = 'refs/heads/main' ]] || exit 1
  dirty=$(g status --porcelain --untracked-files=all --ignore-submodules=none)
  [[ -z "$dirty" ]] || { print -u2 '저장소 변경 사항을 먼저 보존하세요.'; exit 1; }
  g apply --check --index --binary "$patch"${action === "apply" ? `\n  g apply --index --binary "$patch"` : ""}
)`
    : `& {
  $ErrorActionPreference = 'Stop'
  $repo = 'C:\\work\\payments-api'
  $patch = 'C:\\Users\\dev\\AppData\\Roaming\\com.vdibridge.desktop\\patches\\${ids[0]}.patch'
  git -C $repo apply --check --index --binary $patch${action === "apply" ? "\n  if ($LASTEXITCODE -ne 0) { throw '패치 검사를 통과하지 못했습니다.' }\n  git -C $repo apply --index --binary $patch" : ""}
}`;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function operation(r: Record<string, any>) {
  switch (r.op) {
    case "overview":
      return links();
    case "project_settings": {
      const link = links().find(l => l.project === r.project && l.peer === r.peer);
      if (!link) throw Error("연결된 프로젝트를 선택하세요.");
      const {target_env, delivery_mode, relay_peer} = r;
      Object.assign(link, {target_env, delivery_mode, relay_peer});
      return null;
    }
    case "list":
      return r.offset ? [] : r.history ? history : ids.slice(0, 8).map((id) => [id, details[id].status]);
    case "detail":
      return details[r.id];
    case "paths":
      return r.offset ? [] : paths;
    case "export":
      return ids[1];
    case "receive":
      if (!r.text.startsWith("VDIBRIDGE/1 "))
        throw "전달 코드 형식이 올바르지 않습니다. VDIBRIDGE/1로 시작하는 줄을 모두 붙여 넣으세요.";
      return ids[0];
    case "open":
      return ids[0];
    case "read_clipboard":
      return `VDIBRIDGE/1 1/1 ${hex("envelope").slice(0, 48)}`;
    case "copy":
      return r.split ? 3 : 1;
    case "command":
      return command(r.shell, r.action);
    case "git":
      return { text: r.action === "review" ? diff : "", pages: 1 };
    case "check":
      details[r.id].status = "checked";
      return null;
    case "apply":
    case "verify":
      details[r.id].status = "applied";
      details[r.id].ack = ids[8];
      return ids[8];
    case "folder":
      return { root, hash: hex("head") };
    case "contact_read": {
      const terminal = !r.text.includes('"hash":"');
      return {
        contact: { project: "payments-api", device: hex("terminal"), hash: terminal ? null : hex("head"), tree: hex("tree").slice(0, 40), omit: [] },
        folder: { root, hash: hex("head"), tree: hex("tree").slice(0, 40) },
      };
    }
    case "connect":
      fixtures.push({
        target_env: r.target_env,
        delivery_mode: r.delivery_mode,
        relay_peer: r.relay_peer,
        terminal: r.expected.startsWith("tree:"),
        project: r.project,
        peer: r.peer,
        root,
        authority: r.authority,
        baseline: hex("baseline"),
      });
      return null;
    default:
      return null;
  }
}
let invited: { address: string; device: string; fingerprint: string } | undefined;
async function network(r: Record<string, any>) {
  switch (r.op) {
    case "overview":
      return info;
    case "info":
      return {
        listen_candidates: [
          { label: "Tailscale (100.88.12.4:47321)", kind: "tailscale", address: "100.88.12.4:47321" },
          { label: "이 PC 내부 테스트 (127.0.0.1:47321)", kind: "loopback", address: "127.0.0.1:47321" },
          { label: "사내 LAN (192.168.10.31:47321)", kind: "lan", address: "192.168.10.31:47321" },
        ],
        tailscale_peers: [
          { name: "host-win11", address: "host-win11.tailnet.ts.net:47321", online: true },
          { name: "build-mac", address: "build-mac.tailnet.ts.net:47321", online: false },
        ],
        pair_invite: info.listener ? `VDIBRIDGE-PAIR/1 address=${info.listener} device=${ME} fingerprint=${info.fingerprint}` : null,
      };
    case "start":
      return (info.listener = r.address);
    case "stop":
      info.listener = null;
      return null;
    case "parse_pair": {
      const [, address, device, fingerprint] = r.text.split(" ").map((f: string) => f.slice(f.indexOf("=") + 1));
      if (!r.text.startsWith("VDIBRIDGE-PAIR/1 ") || !fingerprint) throw "페어링 초대문 형식을 확인하세요.";
      return (invited = { address, device, fingerprint });
    }
    case "pair":
      if (!peers.some(([id]) => id === r.device)) peers.push([r.device, r.address]);
      return null;
    case "unpair":
      peers.splice(peers.findIndex(([id]) => id === r.peer), 1);
      return null;
    case "inbox":
      return r.page ? [] : inbox;
    case "inspect":
      return [
        ["fixtures/sample-db.sqlite", 734003200],
        ["fixtures/schema.sql", 18432],
        ["fixtures/README.md", 2210],
      ];
    case "tailscale":
      return "Running / 100.88.12.4, fd7a:115c:a1e0::4";
    case "probe":
      return invited?.address === r.address
        ? { device: invited.device, fingerprint: invited.fingerprint }
        : { device: hex("probe"), fingerprint: hex("peer-fingerprint") };
    case "browse":
      return !r.share
        ? [["share-a", "release-builds"], ["share-b", "design-assets"]]
        : r.path
          ? [["v0.1.0-x64-setup.exe", false], ["checksums.txt", false]]
          : [["windows", true], ["macos", true], ["RELEASE_NOTES.md", false]];
    default:
      return null;
  }
}
const demo = q.has("demo")
  ? (await import("../demo/session.js")).session({ info, details, history, links, ids, root, inbox, windows, job, emit })
  : null;
(globalThis as any).isTauri = true;
mockIPC(
  async (cmd, args: any) => {
    await sleep(q.has("slow") ? 1500 : 40);
    if (cmd === "diagnostics")
      return { device: ME, role, os: windows ? "windows" : "macos", arch: windows ? "x86_64" : "aarch64", git: { Ok: "git version 2.47.1" } };
    if (cmd === "set_role") return (role = args.role);
    if (cmd === "operation") return structuredClone(await (demo?.operation(args.request) ?? operation(args.request)));
    if (cmd === "network") return structuredClone(await (demo?.network(args.request) ?? network(args.request)));
    return null;
  },
  { shouldMockEvents: true },
);
await import("/src/main.tsx");
let done = 734003200;
setInterval(() => {
  done = Math.min(done + (8 << 20), 1073741824);
  void emit("network-update", { id: "job-out-2", done, total: 1073741824 });
}, 400);
