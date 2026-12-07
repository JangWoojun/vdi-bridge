import { PrivateNetwork, RoleCard, Storage } from "./NetSettings";
import { FileShare } from "./FileShare";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Connection, Project } from "./Project";
import { PackageView } from "./PackageView";
import {
  op,
  type Diag,
  type Role,
  type Detail,
  type Link,
  type Run,
} from "./api";
import { NetworkProvider, net, useNet } from "./Network";
import { Empty, Flow, Mark, Pager, Status } from "./ui";
import "./style.css";
const pages = [
  "프로젝트",
  "받은 항목",
  "파일 공유",
  "기기·설정",
  "이력",
] as const;
type Page = (typeof pages)[number];
const intro: Record<Page, string> = {
  프로젝트: "변경을 보내고 VDI에서 바뀐 코드를 가져옵니다.",
  "받은 항목": "받은 패키지를 검사하고 적용합니다.",
  "파일 공유": "등록한 PC와 파일을 주고받습니다.",
  "기기·설정": "역할, 프로젝트 연결, 사설망, 저장 위치를 정합니다.",
  이력: "주고받은 기록을 다시 엽니다.",
};
function App() {
  const { info, refresh: refreshNet, error: netError, dismiss } = useNet();
  const [page, P] = useState<Page>("프로젝트"),
    [diag, D] = useState<Diag>(),
    [links, L] = useState<Link[]>([]),
    [key, K] = useState(0);
  const [detail, V] = useState<Detail>(),
    [part, B] = useState(0),
    [rows, R] = useState<[string, string][]>([]),
    [offset, O] = useState(0);
  const [text, T] = useState(""),
    [notice, N] = useState(""),
    [error, E] = useState(""),
    [busy, S] = useState(false);
  const [pendingAck, setPendingAck] = useState<{ text: string; id: string }>();
  const active = useRef(false);
  const link = links[key];
  const relay = diag?.role === "relay";
  const run: Run = async (f, msg) => {
    if (active.current) return;
    active.current = true;
    S(true);
    E("");
    N("");
    try {
      await f();
      if (msg) N(msg);
    } catch (e) {
      E(String(e));
    } finally {
      active.current = false;
      S(false);
    }
  };
  async function overview(select?: [string, string]) {
    const v = await op<Link[]>("overview");
    L(v);
    if (select)
      K(
        Math.max(
          0,
          v.findIndex((l) => l.project === select[0] && l.peer === select[1]),
        ),
      );
  }
  async function refresh() {
    if (!isTauri()) throw Error("VDI Bridge 앱에서 실행하세요.");
    D(await invoke("diagnostics"));
    await overview();
  }
  async function list(history: boolean, n = 0) {
    R(await op("list", { history, offset: n }));
    O(n);
  }
  async function load(id: string, p = 0) {
    V(await op("detail", { id, page: p }));
    B(p);
    await net("drop_mode", { active: false });
    const history = page === "이력";
    if (!history) P("받은 항목");
    await list(history, history || page === "받은 항목" ? offset : 0);
    // 한 열 배치에서는 새로 연 패키지가 목록 아래에 있어 화면을 옮겨 준다.
    if (id !== detail?.id && matchMedia("(max-width: 860px)").matches)
      document.querySelector("main article")?.scrollIntoView();
  }
  async function nav(p: Page) {
    await net("drop_mode", { active: p === "파일 공유" });
    P(p);
    if (p === "받은 항목" || p === "이력") await list(p === "이력");
    else if (p === "프로젝트") await overview();
  }
  useEffect(() => {
    void run(refresh);
    if (!isTauri()) return;
    const off = listen<{ Ok: string } | { Err: string }>(
      "package-drop",
      ({ payload }) => {
        if ("Err" in payload) E(payload.Err);
        else if (active.current)
          N("드롭한 패키지를 보관했습니다. 받은 항목에서 확인하세요.");
        else void run(() => load(payload.Ok), "파일을 가져왔습니다.");
      },
    );
    return () => {
      void off.then((f) => f());
    };
  }, []);
  useEffect(() => {
    if (!isTauri() || (page !== "받은 항목" && page !== "이력")) return;
    const off = listen<{ refresh?: boolean }>(
      "network-update",
      ({ payload }) => {
        if (payload.refresh)
          void list(page === "이력", offset).catch((e) => E(String(e)));
      },
    );
    return () => {
      void off.then((f) => f());
    };
  }, [page, offset]);
  function role(role: Role) {
    run(
      async () => {
        await invoke("set_role", { role });
        V(undefined);
        setPendingAck(undefined);
        await refresh();
        await refreshNet();
      },
      role === "relay"
        ? "중간 전달 PC로 바꿨습니다."
        : "작업용 PC로 바꿨습니다.",
    );
  }
  const [tone, status] = relay
    ? info?.listener
      ? ["ok", "전달 PC · 사설망 수신 중"]
      : ["off", "전달 PC"]
    : info?.listener
      ? ["ok", "사설망 수신 중"]
      : link
        ? ["ok", "프로젝트 연결됨"]
        : ["off", "연결 전"];
  const pieces = text.split("\n").filter(Boolean).length;
  return (
    <>
      <header className="top">
        <div className="bar">
          <strong className="brand">
            <img src="/logo.svg" alt="" className="brand-logo" />
            VDI Bridge
          </strong>
          {!relay && (
            <select
              className="project"
              aria-label="현재 프로젝트"
              disabled={busy || !links.length}
              value={key}
              onChange={(e) => K(Number(e.target.value))}
            >
              {links.length ? (
                links.map((l, i) => (
                  <option key={i} value={i}>
                    {l.project} / {l.peer.slice(0, 8)}
                  </option>
                ))
              ) : (
                <option>프로젝트 없음</option>
              )}
            </select>
          )}
          <span
            className="conn"
            data-tone={tone}
            title={info?.listener ?? undefined}
          >
            {status}
          </span>
        </div>
        <nav aria-label="화면">
          <div className="tabs">
            {pages.map((p) => (
              <button
                disabled={busy}
                key={p}
                aria-current={page === p ? "page" : undefined}
                onClick={() => run(() => nav(p))}
              >
                {p}
              </button>
            ))}
          </div>
        </nav>
      </header>
      <main>
        <div className="head">
          <h1>{page}</h1>
          <p>
            {relay && page === "받은 항목"
              ? "Mac 패키지를 열어 VDI 명령으로 넘깁니다."
              : intro[page]}
          </p>
        </div>
        <fieldset disabled={busy}>
          {page === "프로젝트" &&
            (relay ? (
              <Empty title="중간 전달 PC는 프로젝트를 쓰지 않습니다">
                <p>받은 항목에서 Mac 패키지를 열어 VDI 명령을 복사하세요.</p>
                <button
                  className="primary"
                  onClick={() => run(() => nav("받은 항목"))}
                >
                  받은 항목 열기
                </button>
              </Empty>
            ) : link ? (
              <Project
                key={JSON.stringify([link.project, link.peer])}
                refresh={overview}
                link={link}
                os={diag?.os}
                run={run}
                open={load}
                inbox={() => run(() => nav("받은 항목"))}
              />
            ) : (
              diag && (
                <Empty title="연결된 프로젝트가 없습니다">
                  <p>저장소를 고르고 VDI 쪽과 내용을 맞추면 연결됩니다.</p>
                  <button
                    className="primary"
                    onClick={() => run(() => nav("기기·설정"))}
                  >
                    프로젝트 연결 시작
                  </button>
                </Empty>
              )
            ))}
          {page === "파일 공유" && <FileShare run={run} />}
          {page === "기기·설정" && (
            <div className="settings">
              <RoleCard
                diag={diag}
                choose={role}
                recheck={() => run(refresh)}
              />
              {diag?.role === "work" && (
                <Connection
                  run={run}
                  first={!links.length}
                  connected={async (l) => {
                    await overview(l);
                    await nav("프로젝트");
                  }}
                />
              )}
              <PrivateNetwork run={run} />
              <Storage run={run} />
            </div>
          )}
          {(page === "받은 항목" || page === "이력") && (
            <div className="split">
              <div className="stack">
                {page === "받은 항목" && (
                  <section className="card">
                    <h2>패키지 가져오기</h2>
                    {relay && (
                      <Flow
                        steps={[
                          "Mac 패키지 열기",
                          "VDI PowerShell 적용 명령 복사",
                          "VDI 터미널에 붙여넣기",
                        ]}
                      />
                    )}
                    <div className="actions">
                      <button
                        onClick={() => run(async () => load(await op("open")))}
                      >
                        파일 열기
                      </button>
                      <button
                        onClick={() =>
                          run(async () => {
                            const clip = await op<string>("read_clipboard");
                            T((v) => (v ? v + "\n" + clip : clip));
                          })
                        }
                      >
                        클립보드에서 추가
                      </button>
                    </div>
                    <label>
                      코드 붙여넣기
                      <textarea
                        className="mono"
                        rows={3}
                        placeholder="VDIBRIDGE/1 …"
                        value={text}
                        onChange={(e) => T(e.target.value)}
                      />
                      <span className="hint">
                        {pieces > 1
                          ? `조각 ${pieces}줄을 모았습니다.`
                          : ".vdibridge 파일은 창에 끌어 놓아도 됩니다."}
                      </span>
                    </label>
                    <button
                      className="primary"
                      disabled={!text}
                      onClick={() =>
                        run(async () => {
                          if (text.trimStart().startsWith("VDIBRIDGE-ACK/1 ")) {
                            const id = await op<string>("manual_ack", {
                              text,
                              approve: false,
                            });
                            await load(id);
                            setPendingAck({ text, id });
                          } else {
                            await load(await op("receive", { text }));
                            setPendingAck(undefined);
                          }
                          T("");
                        })
                      }
                    >
                      코드 가져오기
                    </button>
                    {pendingAck && detail?.id === pendingAck.id && (
                      <div className="callout warn">
                        <p>
                          VDI 완료 코드가 보낸 패키지와 맞습니다. VDI에서 직접
                          받은 코드면 반영하세요.
                        </p>
                        <div className="actions">
                          <button
                            className="primary"
                            onClick={() =>
                              run(async () => {
                                await op("manual_ack", {
                                  text: pendingAck.text,
                                  approve: true,
                                });
                                await load(pendingAck.id);
                                setPendingAck(undefined);
                                await overview();
                              }, "적용 확인을 반영했습니다.")
                            }
                          >
                            반영하고 기준 갱신
                          </button>
                          <button onClick={() => setPendingAck(undefined)}>
                            취소
                          </button>
                        </div>
                      </div>
                    )}
                  </section>
                )}
                <section className="card">
                  <h2>{page === "이력" ? "작업 기록" : "보관한 패키지"}</h2>
                  {rows.length ? (
                    <div className="rows scroll">
                      {rows.map(([id, status], i) => (
                        <button
                          key={i}
                          className="row"
                          aria-current={detail?.id === id || undefined}
                          onClick={() =>
                            run(() =>
                              id.startsWith("net:")
                                ? nav(
                                    status.includes("패키지")
                                      ? "받은 항목"
                                      : status.includes("페어링")
                                        ? "기기·설정"
                                        : "파일 공유",
                                  )
                                : load(id),
                            )
                          }
                        >
                          <Status s={status} />
                          <code>{id.replace(/^net:/, "")}</code>
                        </button>
                      ))}
                    </div>
                  ) : (
                    <p className="hint">
                      {page === "이력"
                        ? "기록이 없습니다."
                        : "보관한 패키지가 없습니다."}
                    </p>
                  )}
                  <Pager
                    page={offset / 50}
                    more={rows.length >= 50}
                    go={(n) => run(() => list(page === "이력", n * 50))}
                  />
                </section>
              </div>
              {detail && diag ? (
                <PackageView
                  key={detail.id}
                  profile={links.find(
                    (l) =>
                      l.project === detail.project &&
                      l.peer ===
                        (detail.sender === diag.device
                          ? detail.recipient
                          : detail.sender),
                  )}
                  d={detail}
                  diag={diag}
                  run={run}
                  load={load}
                  page={part}
                />
              ) : (
                <Empty title="패키지를 선택하세요">
                  <p>목록에서 고르면 여기에 열립니다.</p>
                </Empty>
              )}
            </div>
          )}
        </fieldset>
      </main>
      <div className="dock">
        {error && (
          <div className="toast err" role="alert">
            <p>{error}</p>
            <button className="ghost sm" onClick={() => E("")}>
              닫기
            </button>
          </div>
        )}
        {netError && (
          <div className="toast err" role="alert">
            <p>{netError}</p>
            <button className="ghost sm" onClick={dismiss}>
              닫기
            </button>
          </div>
        )}
        <div role="status">
          {busy && (
            <div className="toast busy">
              <p>처리 중…</p>
              <button className="sm" onClick={() => void invoke("cancel")}>
                작업 취소
              </button>
            </div>
          )}
          {notice && (
            <div className="toast ok">
              <Mark tone="ok" />
              <p>{notice}</p>
              <button className="ghost sm" onClick={() => N("")}>
                닫기
              </button>
            </div>
          )}
        </div>
      </div>
    </>
  );
}
createRoot(document.getElementById("root")!).render(
  <NetworkProvider>
    <App />
  </NetworkProvider>,
);
