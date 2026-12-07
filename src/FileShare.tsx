import { useState, useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { isTauri } from "@tauri-apps/api/core";
import { net, useNet, PeerSelect } from "./Network";
import { bytes, type Run } from "./api";
import { Pager, Status } from "./ui";
function TransferProgress({ id }: { id: string }) {
  const [value, setValue] = useState<{ done: number; total: number }>();
  useEffect(() => {
    let active = true;
    const off = listen<{ id?: string; done?: number; total?: number }>(
      "network-update",
      ({ payload }) => {
        if (
          active &&
          payload.id === id &&
          typeof payload.done === "number" &&
          typeof payload.total === "number"
        ) {
          setValue({ done: payload.done, total: payload.total });
        }
      },
    );
    return () => {
      active = false;
      void off.then((unlisten) => unlisten());
    };
  }, [id]);
  if (!value) return null;
  return (
    <div className="progress">
      <progress
        aria-label="전송 진행률"
        value={value.done}
        max={value.total || 1}
      />
      <small>
        {Math.round(value.done / 1048576)} / {Math.ceil(value.total / 1048576)}{" "}
        MiB
      </small>
    </div>
  );
}
const stat: Record<string, string> = {
  queued: "전송 준비",
  pending: "수락 대기",
  approved: "수락함",
  active: "전송 중",
  interrupted: "중단됨",
  complete: "완료",
  rejected: "거절함",
  cancelled: "취소함",
};
const policies: Record<string, string> = {
  skip: "기존 파일 유지",
  rename: "새 이름으로 받기",
  overwrite: "기존 파일 덮어쓰기",
};
export function FileShare({ run }: { run: Run }) {
  const { info, peer, refresh, page, setPage } = useNet(),
    [policy, Y] = useState("skip"),
    [inspect, J] = useState(""),
    [items, I] = useState<[string, number][]>([]),
    [ip, IP] = useState(0);
  const [inbox, B] = useState<string[]>([]),
    [bp, BP] = useState(0),
    [remote, L] = useState<[string, string | boolean][]>([]),
    [share, S] = useState(""),
    [path, P] = useState(""),
    [rp, RP] = useState(0),
    [browsed, BR] = useState(false);
  function action(op: string, args: Record<string, unknown> = {}) {
    run(async () => {
      await net(op, args);
      await refresh();
    });
  }
  function contents(id: string, n: number) {
    run(async () => {
      I(await net("inspect", { id, page: n }));
      J(id);
      IP(n);
    });
  }
  function loadInbox(n: number) {
    run(async () => {
      B(await net("inbox", { page: n }));
      BP(n);
    });
  }
  function browse(s = "", p = "", n = 0) {
    run(async () => {
      L(await net("browse", { peer, share: s, path: p, page: n }));
      S(s);
      P(p);
      RP(n);
      BR(true);
    });
  }
  useEffect(() => {
    L([]);
    S("");
    P("");
    BR(false);
  }, [peer]);
  useEffect(() => {
    if (!isTauri()) return;
    void net("inbox", { page: bp })
      .then((v) => B(v as string[]))
      .catch(() => {});
  }, [info, bp]);
  const name = (id: string) =>
    info?.peers.find(([p]) => p === id)?.[1] || id.slice(0, 8);
  return (
    <>
      <div className="toolbar">
        <PeerSelect />
      </div>
      <div className="split even">
        <div className="stack">
          <section className="card">
            <h2>보내기</h2>
            <div className="drop">
              <p>파일이나 폴더를 이 창에 끌어 놓으세요.</p>
              <div className="actions">
                <button onClick={() => action("pick", { folder: false })}>
                  파일 선택
                </button>
                <button onClick={() => action("pick", { folder: true })}>
                  폴더 추가
                </button>
              </div>
            </div>
            {!!info?.count && (
              <div className="stack-sm">
                <div className="card-head">
                  <span className="hint">선택한 항목 {info.count}개</span>
                  <button
                    className="ghost sm"
                    onClick={() => action("clear_selection")}
                  >
                    선택 지우기
                  </button>
                </div>
                <ul className="names scroll">
                  {info.selected.map((p) => (
                    <li key={p}>{p}</li>
                  ))}
                </ul>
              </div>
            )}
            <button
              className="primary"
              disabled={!peer || !info?.count}
              onClick={() => action("send", { peer })}
            >
              {info?.count || 0}개 보내기
            </button>
          </section>
          <section className="card">
            <h2>전송</h2>
            {!info?.jobs.length && (
              <p className="hint">보내거나 받은 파일이 없습니다.</p>
            )}
            <div className="jobs">
              {info?.jobs.map((j) => (
                <div
                  className="transfer"
                  key={j.id}
                  data-direction={j.direction}
                  data-status={j.status}
                >
                  <div className="card-head">
                    <strong>
                      {j.first || "선택한 파일"}
                      {j.count > 1 && ` 외 ${j.count - 1}개`}
                    </strong>
                    <Status s={j.status} label={stat[j.status]} />
                  </div>
                  <p className="meta">
                    {j.direction === "out" ? "보내기" : "받기"} ·{" "}
                    {name(j.peer)}
                  </p>
                  {j.status === "active" && <TransferProgress id={j.id} />}
                  {j.skipped > 0 && (
                    <p className="hint">기존 파일 {j.skipped}개를 유지했습니다.</p>
                  )}
                  {j.detail && <p className="hint">{j.detail}</p>}
                  <div className="actions">
                    {j.status === "pending" && j.direction === "in" && (
                      <>
                        <button
                          className="primary sm"
                          onClick={() =>
                            action("decide", { id: j.id, accept: true, policy })
                          }
                        >
                          수락
                        </button>
                        <button
                          className="danger sm"
                          onClick={() =>
                            action("decide", { id: j.id, accept: false, policy })
                          }
                        >
                          거절
                        </button>
                        <span className="hint">같은 이름: {policies[policy]}</span>
                      </>
                    )}
                    {["active", "approved", "queued"].includes(j.status) && (
                      <button
                        className="sm"
                        onClick={() => action("cancel_transfer", { id: j.id })}
                      >
                        취소
                      </button>
                    )}
                    {["interrupted", "cancelled"].includes(j.status) && (
                      <button
                        className="sm"
                        onClick={() => action("retry_transfer", { id: j.id })}
                      >
                        {j.direction === "in" ? "이어받기 허용" : "재시도"}
                      </button>
                    )}
                    <button
                      className="ghost sm"
                      aria-expanded={inspect === j.id}
                      onClick={() =>
                        inspect === j.id ? J("") : contents(j.id, 0)
                      }
                    >
                      파일 목록
                    </button>
                  </div>
                  {inspect === j.id && (
                    <>
                      <ul className="names scroll">
                        {items.map(([p, n]) => (
                          <li key={p}>
                            {p} <span className="hint">{bytes(n)}</span>
                          </li>
                        ))}
                      </ul>
                      <Pager
                        page={ip}
                        more={items.length >= 50}
                        go={(p) => contents(j.id, p)}
                      />
                    </>
                  )}
                </div>
              ))}
            </div>
            <Pager
              page={page}
              more={(info?.jobs.length || 0) >= 50}
              go={setPage}
            />
          </section>
        </div>
        <div className="stack">
          <section className="card">
            <div className="card-head">
              <h2>받은 편지함</h2>
              <button className="sm" onClick={() => action("reveal")}>
                폴더 열기
              </button>
            </div>
            <label className="inline">
              같은 이름의 파일을 받을 때
              <select value={policy} onChange={(e) => Y(e.target.value)}>
                {Object.entries(policies).map(([k, v]) => (
                  <option key={k} value={k}>
                    {v}
                  </option>
                ))}
              </select>
            </label>
            {inbox.length ? (
              <ul className="names scroll">
                {inbox.map((n, i) => (
                  <li key={i}>{n}</li>
                ))}
              </ul>
            ) : (
              <p className="hint">받은 파일이 없습니다.</p>
            )}
            <Pager page={bp} more={inbox.length >= 50} go={loadInbox} />
          </section>
          <section className="card">
            <h2>읽기 전용 공유 폴더</h2>
            <p className="hint">등록한 PC가 내 폴더의 파일을 내려받을 수 있습니다.</p>
            <div className="stack-sm">
              <div className="card-head">
                <h3>내 공유</h3>
                <button className="sm" onClick={() => action("share")}>
                  내 폴더 공개
                </button>
              </div>
              {info?.shares.length ? (
                info.shares.map(([id, p]) => (
                  <div className="path" key={id}>
                    <code>{p}</code>
                    <button
                      className="ghost sm danger"
                      onClick={() => action("unshare", { id })}
                    >
                      공개 중지
                    </button>
                  </div>
                ))
              ) : (
                <p className="hint">공개한 폴더가 없습니다.</p>
              )}
            </div>
            <div className="stack-sm">
              <div className="card-head">
                <h3>상대 기기의 폴더</h3>
                <button className="sm" disabled={!peer} onClick={() => browse()}>
                  공유 목록 조회
                </button>
              </div>
              {share && (
                <div className="crumbs">
                  <button
                    className="ghost sm"
                    onClick={() =>
                      path
                        ? browse(share, path.split("/").slice(0, -1).join("/"))
                        : browse()
                    }
                  >
                    상위 폴더
                  </button>
                  <code>{path || "공유 폴더 최상위"}</code>
                </div>
              )}
              <div className="scroll">
                {remote.map(([n, value]) => {
                  const full = path ? `${path}/${n}` : n;
                  return (
                    <div key={n} className="path">
                      {typeof value === "string" ? (
                        <button className="ghost entry" onClick={() => browse(n)}>
                          {value}
                        </button>
                      ) : value ? (
                        <button
                          className="ghost entry"
                          onClick={() => browse(share, full)}
                        >
                          {n} /
                        </button>
                      ) : (
                        <>
                          <code>{n}</code>
                          <button
                            className="sm"
                            onClick={() =>
                              action("download", {
                                peer,
                                share,
                                path: full,
                                policy,
                              })
                            }
                          >
                            받기
                          </button>
                        </>
                      )}
                    </div>
                  );
                })}
              </div>
              {browsed && !remote.length && (
                <p className="hint">공개된 항목이 없습니다.</p>
              )}
              {share && (
                <Pager
                  page={rp}
                  more={remote.length >= 50}
                  go={(n) => browse(share, path, n)}
                />
              )}
            </div>
          </section>
        </div>
      </div>
    </>
  );
}
