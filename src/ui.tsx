import type { ReactNode } from "react";
import { states } from "./api";

// 색만으로 상태를 구분하지 않도록 아이콘과 글자를 함께 쓴다.
const tones: Record<string, "ok" | "warn" | "err"> = {
  synced: "ok",
  partial: "ok",
  applied: "ok",
  receipt: "ok",
  complete: "ok",
  "파일 전송 완료": "ok",
  "기기 페어링": "ok",
  "수신 수락": "ok",
  failed: "err",
  recovery: "warn",
  conflict_files_created: "warn",
  late: "warn",
  interrupted: "warn",
  "파일 전송 중단": "warn",
};
const marks = {
  ok: <path d="M2.5 6.5 5 9l4.5-5.5" />,
  warn: (
    <>
      <path d="M6 2.5v4.5" />
      <circle cx="6" cy="9.4" r="1" />
    </>
  ),
  err: <path d="m3.2 3.2 5.6 5.6m0-5.6-5.6 5.6" />,
  info: <circle cx="6" cy="6" r="1.6" fill="currentColor" />,
};
export function Mark({ tone }: { tone: keyof typeof marks }) {
  return (
    <svg className="mark-icon" viewBox="0 0 12 12" aria-hidden="true">
      {marks[tone]}
    </svg>
  );
}
export function Status({ s, label }: { s: string; label?: string }) {
  const tone = tones[s] ?? "info";
  return (
    <span className={`badge ${tone}`}>
      <Mark tone={tone} />
      {label ?? states[s] ?? s}
    </span>
  );
}
export function Pager({
  page,
  more,
  go,
  total,
  prev = "이전",
  next = "다음",
}: {
  page: number;
  more: boolean;
  go: (page: number) => void;
  total?: number;
  prev?: string;
  next?: string;
}) {
  if (!page && !more) return null;
  return (
    <div className="pager">
      <button className="sm" disabled={!page} onClick={() => go(page - 1)}>
        {prev}
      </button>
      <span>
        {page + 1}
        {total ? ` / ${total}` : ""}
      </span>
      <button className="sm" disabled={!more} onClick={() => go(page + 1)}>
        {next}
      </button>
    </div>
  );
}
// 지금 해야 할 순서를 번호 붙은 짧은 줄로 보여 준다.
export function Flow({ title, steps }: { title?: string; steps: string[] }) {
  return (
    <div className="flow">
      {title && <strong>{title}</strong>}
      <ol>
        {steps.map((s, i) => (
          <li key={i}>{s}</li>
        ))}
      </ol>
    </div>
  );
}
export function Empty({
  title,
  children,
}: {
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className="card empty">
      <strong>{title}</strong>
      {children}
    </div>
  );
}
