import { invoke } from "@tauri-apps/api/core";
export type Role = "work" | "relay";
export type Diag = {
  device: string;
  role: Role;
  os: string;
  arch: string;
  git: { Ok: string } | { Err: string };
};
export type TargetEnv = "vdi_terminal" | "app";
export type DeliveryMode = "clipboard" | "file" | "private";
export type ProjectSettings = {
  target_env: TargetEnv;
  delivery_mode: DeliveryMode;
  relay_peer: string | null;
};
export const envs: Record<TargetEnv, [string, string]> = {
  vdi_terminal: [
    "VDI에 앱 없음 · PowerShell 복붙",
    "VDI에서는 PowerShell에 명령만 붙여 넣습니다.",
  ],
  app: ["상대에도 앱 설치됨", "상대 앱이 패키지를 받아 적용합니다."],
};
export const methods: Record<DeliveryMode, [string, string]> = {
  clipboard: ["클립보드 복사", "텍스트 복붙만 가능할 때"],
  file: [".vdibridge 파일 저장", "메신저·메일·공유폴더에 파일로 넘길 때"],
  private: [
    "사설망 바로 전송",
    "같은 망/Tailscale의 호스트·상대 앱에 바로 보낼 때",
  ],
};
export const summary = (s: ProjectSettings) =>
  `${s.target_env === "vdi_terminal" ? "VDI에 앱 없음" : "상대 앱 설치됨"} · ${
    s.delivery_mode === "private"
      ? s.target_env === "vdi_terminal"
        ? "사설망(호스트 경유)"
        : "사설망 전송"
      : s.delivery_mode === "file"
        ? ".vdibridge 파일"
        : "클립보드 복붙"
  }`;
export type Link = ProjectSettings & {
  terminal?: boolean;
  project: string;
  peer: string;
  root: string;
  authority: string;
  baseline: string;
};
export type Detail = {
  terminal?: {
    imported: boolean;
    peer: string;
    base: string;
    target: string;
  } | null;
  id: string;
  project: string;
  sender: string;
  recipient: string;
  scope: string;
  range: string;
  kind: string;
  base: string;
  target: string;
  created: number;
  payload_sha256: string;
  bytes: number;
  wire_bytes: number;
  max_bytes: number;
  status: string;
  files: { path: string; before: BlobInfo | null; after: BlobInfo | null }[];
  count: number;
  diff: string;
  root: string | null;
  upstream: string | null;
  branch: string | null;
  patch: string | null;
  ack: string | null;
  receipt: { package: string } | null;
};
export type BlobInfo = { sha256: string; mode: number; bytes: number };
export type Run = (task: () => Promise<void>, notice?: string) => void;
export const op = <T>(op: string, fields: Record<string, unknown> = {}) =>
  invoke<T>("operation", { request: { op, ...fields } });
export const ranges: Record<string, string> = {
  since_sync: "마지막 동기화 이후",
  working_tree: "작업 폴더",
  staged: "스테이징한 변경",
  commit_range: "커밋 범위",
};
export const states: Record<string, string> = {
  exported: "내보냄",
  delivered: "전달됨",
  waiting: "확인 대기",
  received: "수신됨",
  checked: "검사됨",
  applying: "적용 중",
  applied: "적용됨",
  receipt: "완료 코드 준비",
  synced: "동기화 완료",
  partial: "부분 동기화 완료",
  failed: "검사 실패",
  late: "이전 기준 확인",
  // 이전 버전이 이력에 남긴 문구
  "비서명 VDI 영수증 수동 승인": "VDI 완료 코드 수동 반영",
  recovery: "복구 필요",
  conflict_files_created: "충돌 파일 생성됨",
};
export const bytes = (n: number) =>
  n < 1024
    ? `${n.toLocaleString()} B`
    : n < 1048576
      ? `${(n / 1024).toFixed(1)} KiB`
      : `${(n / 1048576).toFixed(1)} MiB`;
