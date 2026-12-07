import { host, net, PeerSelect, useNet } from "./Network";
import { Fragment, useState, type ReactNode } from "react";
import {
  bytes,
  op,
  ranges,
  type BlobInfo,
  type Detail,
  type ProjectSettings,
  type Diag,
  type Run,
} from "./api";
import { Flow, Pager, Status } from "./ui";
const kinds: Record<string, string> = {
  patch: "패치",
  files: "파일 묶음",
  receipt: "완료 코드",
};
const guide: Record<string, string> = {
  failed:
    "저장소에 남은 변경이 없는지, 브랜치가 맞는지 확인하고 다시 검사하세요.",
  recovery:
    "적용이 중간에 멈췄습니다. 저장소를 확인하고 적용 결과 확인을 누르세요.",
  conflict_files_created:
    "충돌을 해결해 스테이징한 뒤 적용 결과 확인을 누르세요.",
  late: "기준이 바뀐 뒤 도착한 완료 코드라 기준을 갱신하지 않았습니다.",
  waiting: "상대가 적용하고 보낼 완료 코드를 기다립니다.",
};
const commands = {
  check: "검사 명령",
  apply: "검사 후 적용 명령",
  review: "변경 확인 명령",
  commit: "커밋 명령",
};
type Command = keyof typeof commands;
type Method = "terminal" | "private" | "clipboard" | "file";
const blob = (b: BlobInfo) =>
  `${bytes(b.bytes)} · ${b.mode.toString(8)} · ${b.sha256}`;
// diff 줄은 텍스트 노드로만 그린다. 앞 기호(+, -, @@)는 그대로 두고 색은 보조로만 쓴다.
function tone(l: string) {
  if (l.startsWith("diff --git ")) return "file";
  if (
    /^(index |old mode|new mode|deleted file mode|new file mode|similarity index|dissimilarity index|rename from|rename to|copy from|copy to|--- (a\/|\/dev\/null)|\+\+\+ (b\/|\/dev\/null)|GIT binary patch|Binary files )/.test(
      l,
    )
  )
    return "meta";
  if (l.startsWith("@@")) return "hunk";
  if (l.startsWith("+")) return "add";
  if (l.startsWith("-")) return "del";
}
function Diff({ text }: { text: string }) {
  const rows = text.split("\n");
  return (
    <pre className="diff">
      <code>
        {rows.map((l, i) => (
          <span key={i} className={tone(l)}>
            {i < rows.length - 1 ? l + "\n" : l}
          </span>
        ))}
      </code>
    </pre>
  );
}
export function PackageView({
  d,
  profile,
  diag,
  run,
  load,
  page,
}: {
  d: Detail;
  profile?: ProjectSettings;
  diag: Diag;
  run: Run;
  load: (id: string, page?: number) => Promise<void>;
  page: number;
}) {
  const { info, peer: chosen } = useNet();
  const [split, S] = useState(false),
    [idx, I] = useState(1),
    [count, C] = useState<number>(),
    [override, pick] = useState<string>();
  const [three, T] = useState(false),
    [shell, H] = useState(diag.os === "windows" ? "power_shell" : "zsh"),
    [msg, M] = useState(""),
    [confirmed, F] = useState(false),
    [push, Y] = useState(false);
  const [preview, V] = useState<{ key: Command; text: string }>(),
    [review, R] = useState<{ text: string; pages: number }>(),
    [reviewPage, Q] = useState(0),
    [term, U] = useState(false);
  const action = (
    name: string,
    args: Record<string, unknown> = {},
    notice?: string,
  ) =>
    run(async () => {
      try {
        await op(name, { id: d.id, ...args });
      } finally {
        await load(d.id, page);
      }
    }, notice);
  function command(key: Command, copy: boolean) {
    run(
      async () => {
        V({
          key,
          text: await op<string>("command", {
            id: d.id,
            shell,
            action: key,
            message: msg,
            copy,
          }),
        });
      },
      copy
        ? "명령을 복사했습니다. 선택한 셸에서 내용을 확인한 뒤 실행하세요."
        : "명령을 생성했습니다.",
    );
  }
  function staged(n: number) {
    run(async () => {
      R(await op("git", { id: d.id, action: "review", message: "", page: n }));
      Q(n);
    });
  }
  const address = (id: string) =>
    info?.peers.find(([p]) => p === id)?.[1] ?? "";
  const who = (id: string) =>
    id === diag.device ? "이 기기" : host(address(id)) || id.slice(0, 8);
  const relay = diag.role === "relay";
  const incoming = !!d.root;
  const accept =
    d.kind === "receipt" && diag.role === "work" && diag.device === d.recipient;
  const ready = confirmed && !!msg.trim();
  const next = ["received", "failed"].includes(d.status)
    ? "check"
    : d.status === "checked"
      ? term
        ? "verify"
        : "apply"
      : ["applying", "recovery", "conflict_files_created"].includes(d.status)
        ? "verify"
        : "";
  const primary = (step: string) => (next === step ? "primary" : undefined);
  // VDI에 앱이 없는 연결에서 만든 패치는 PowerShell 적용 명령으로 넘길 수 있다.
  const ps = !!d.terminal && !d.terminal.imported && d.kind === "patch";
  // 프로젝트에서 정한 전달 기기, 등록한 받는 기기, 파일 공유에서 고른 기기 순서로 고른다.
  const auto = profile?.relay_peer
    ? address(profile.relay_peer) && profile.relay_peer
    : address(d.recipient)
      ? d.recipient
      : chosen;
  const target = override ?? auto;
  const mode = profile?.delivery_mode ?? "clipboard";
  const method: Method =
    d.kind === "files"
      ? "file"
      : ps && (relay || (mode === "clipboard" && profile?.target_env !== "app"))
        ? "terminal"
        : relay
          ? d.kind === "receipt" && target
            ? "private"
            : "clipboard"
          : mode === "private" && !target
            ? "clipboard"
            : mode;
  const flows: Record<Method, ReactNode> = {
    terminal: (
      <Flow
        steps={[
          "적용 명령 복사",
          "VDI 저장소의 PowerShell에 붙여넣어 실행",
          `출력된 완료 코드를 ${relay ? "Mac" : "이 PC"}의 받은 항목에 붙여넣기`,
        ]}
      />
    ),
    private: <p className="hint">{who(target)}에 바로 보냅니다.</p>,
    clipboard: (
      <p className="hint">코드를 복사해 상대 앱의 받은 항목에 붙여 넣습니다.</p>
    ),
    file: (
      <p className="hint">파일로 저장해 메신저·메일·공유폴더로 넘깁니다.</p>
    ),
  };
  const controls = (main?: Method): Record<Method, ReactNode> => {
    const cls = (m: Method) => (main === m ? "primary" : undefined);
    return {
      terminal: ps && (
        <button
          className={cls("terminal")}
          onClick={() =>
            run(async () => {
              await op("terminal_command", {
                id: d.id,
                action: "apply",
                message: "",
              });
              await load(d.id, page);
            }, "VDI PowerShell 적용 명령을 복사했습니다.")
          }
        >
          VDI PowerShell 적용 명령 복사
        </button>
      ),
      private: d.kind !== "files" && (
        <div className="send">
          <PeerSelect value={target} onChoose={pick} />
          <button
            className={cls("private")}
            disabled={!target}
            onClick={() =>
              run(async () => {
                await net("packet", { id: d.id, peer: target });
              }, "보냈습니다. 상대 앱이 받아 보관했습니다.")
            }
          >
            기기로 전송
          </button>
        </div>
      ),
      clipboard: d.kind !== "files" && (
        <div className="actions">
          <button
            className={cls("clipboard")}
            onClick={() =>
              run(
                async () => {
                  const n = await op<number>("copy", {
                    id: d.id,
                    split,
                    index: idx - 1,
                  });
                  C(n);
                  await load(d.id, page);
                  if (split && idx < n) I(idx + 1);
                },
                split
                  ? `${count ? `${count}개 중 ` : ""}${idx}번째 조각을 복사했습니다.`
                  : "클립보드에 복사했습니다.",
              )
            }
          >
            {split ? `${idx}번째 조각 복사` : "코드 복사"}
          </button>
          <label className="check">
            <input
              type="checkbox"
              checked={split}
              onChange={(e) => {
                S(e.target.checked);
                I(1);
                C(undefined);
              }}
            />
            조각으로 나눠 복사
          </label>
          {split && (
            <label className="inline">
              조각 번호
              <input
                type="number"
                min={1}
                value={idx}
                onChange={(e) => I(Number(e.target.value))}
              />
              {!!count && <span className="hint">/ {count}</span>}
            </label>
          )}
        </div>
      ),
      file: (
        <button
          className={cls("file")}
          onClick={() => action("save", {}, "패키지 파일을 저장했습니다.")}
        >
          .vdibridge 파일 저장
        </button>
      ),
    };
  };
  const all = (main?: Method) =>
    Object.entries(controls(main))
      .filter(([k, v]) => k !== main && v)
      .map(([k, v]) => <Fragment key={k}>{v}</Fragment>);
  const others = all(method);
  const cmd = (key: Command) => (
    <div className="cmd">
      <span>{commands[key]}</span>
      <span className="actions">
        <button
          className="sm"
          disabled={key === "commit" && !ready}
          aria-expanded={preview?.key === key}
          aria-label={`${commands[key]} 보기`}
          onClick={() =>
            preview?.key === key ? V(undefined) : command(key, false)
          }
        >
          보기
        </button>
        <button
          className="sm"
          disabled={key === "commit" && !ready}
          aria-label={`${commands[key]} 복사`}
          onClick={() => command(key, true)}
        >
          복사
        </button>
      </span>
      {preview?.key === key && <pre className="code">{preview.text}</pre>}
    </div>
  );
  const checkStep = (
    <li>
      <label className="check">
        <input
          type="checkbox"
          checked={three}
          onChange={(e) => T(e.target.checked)}
        />
        원본 blob으로 3-way 적용 시도
      </label>
      <button
        className={primary("check")}
        onClick={() => action("check", { three }, "패치 검사를 통과했습니다.")}
      >
        패치 검사
      </button>
    </li>
  );
  const verifyStep = (hint: string) => (
    <li>
      <button
        className={primary("verify")}
        onClick={() =>
          action("verify", {}, "적용 결과를 확인하고 완료 코드를 만들었습니다.")
        }
      >
        적용 결과 확인
      </button>
      <p className="hint">{hint}</p>
    </li>
  );
  const commitFields = (
    <>
      <label>
        커밋 메시지
        <input
          value={msg}
          onChange={(e) => {
            M(e.target.value);
            F(false);
          }}
        />
      </label>
      <label className="check">
        <input
          type="checkbox"
          checked={confirmed}
          onChange={(e) => F(e.target.checked)}
        />
        스테이징한 변경과 커밋 메시지를 확인했습니다.
      </label>
    </>
  );
  const pages = Math.max(
    1,
    Math.ceil(d.count / 50),
    d.kind === "patch" ? Math.ceil(d.bytes / 8192) : 0,
  );
  return (
    <article className="card">
      <header className="title">
        <div>
          <h2>{d.project}</h2>
          <span className="tag">{kinds[d.kind] ?? d.kind}</span>
          <Status s={d.status} />
        </div>
        <p className="meta">
          {d.terminal?.imported ? "VDI 터미널" : who(d.sender)} →{" "}
          {who(d.recipient)} ·{" "}
          {d.scope === "full" ? "전체 프로젝트" : "일부 파일"} ·{" "}
          {ranges[d.range]} · {bytes(d.wire_bytes)} ·{" "}
          {new Date(d.created * 1000).toLocaleString(undefined, {
            dateStyle: "medium",
            timeStyle: "short",
          })}
        </p>
      </header>
      {d.terminal?.imported && (
        <p className="callout">
          VDI에서 가져온 변경이라 서명이 없습니다. diff를 확인하고 적용하세요.
        </p>
      )}
      {guide[d.status] && <p className="callout warn">{guide[d.status]}</p>}
      {d.ack && (
        <div className="callout">
          <p>완료 코드가 준비됐습니다. 보낸 쪽에 돌려보내세요.</p>
          <button className="primary" onClick={() => run(() => load(d.ack!))}>
            완료 코드 열기
          </button>
        </div>
      )}
      {accept && (
        <div className="callout">
          <p>상대가 보낸 완료 코드입니다. 반영하면 기준이 갱신됩니다.</p>
          <button
            className="primary"
            onClick={() => action("accept", {}, "적용 확인을 반영했습니다.")}
          >
            적용 확인 반영
          </button>
        </div>
      )}
      {!incoming && !accept && (
        <section className="block">
          <h3>
            {d.kind === "receipt"
              ? "완료 코드 돌려보내기"
              : method === "terminal"
                ? "VDI에 붙여넣어 적용"
                : "상대에게 전달"}
          </h3>
          {flows[method]}
          {controls(method)[method]}
          {others.length > 0 && (
            <details>
              <summary>다른 방법으로 전달</summary>
              <div className="stack-sm">{others}</div>
            </details>
          )}
          {ps && (
            <details>
              <summary>VDI 스테이징 확인과 별도 커밋</summary>
              <div className="stack-sm">
                <button
                  onClick={() =>
                    run(async () => {
                      await op("terminal_command", {
                        id: d.id,
                        action: "review",
                        message: "",
                      });
                    }, "변경 확인 명령을 복사했습니다.")
                  }
                >
                  VDI 변경 확인 명령 복사
                </button>
                <label>
                  VDI 커밋 메시지
                  <input value={msg} onChange={(e) => M(e.target.value)} />
                </label>
                <button
                  disabled={!msg.trim()}
                  onClick={() =>
                    run(async () => {
                      await op("terminal_command", {
                        id: d.id,
                        action: "commit",
                        message: msg,
                      });
                    }, "별도 커밋 명령을 복사했습니다.")
                  }
                >
                  VDI 커밋 명령 복사
                </button>
              </div>
            </details>
          )}
        </section>
      )}
      {d.kind !== "receipt" && (
        <section className="block">
          <div className="card-head">
            <h3>변경 파일 {d.count}개</h3>
            <Pager
              page={page}
              total={pages}
              more={
                (page + 1) * 50 < d.count ||
                (d.kind === "patch" && (page + 1) * 8192 < d.bytes)
              }
              go={(n) => run(() => load(d.id, n))}
              prev="이전 페이지"
              next="다음 페이지"
            />
          </div>
          <ul className="changes scroll">
            {d.files.map((f) => {
              const [mark, label] = !f.before
                ? ["+", "추가"]
                : !f.after
                  ? ["−", "삭제"]
                  : ["~", "수정"];
              return (
                <li key={f.path}>
                  <details>
                    <summary>
                      <span className="mark" aria-hidden="true">
                        {mark}
                      </span>
                      <code>{f.path}</code>
                      <span className="hint">{label}</span>
                    </summary>
                    <dl className="kv">
                      {f.before && (
                        <div className="pair">
                          <dt>이전</dt>
                          <dd>
                            <code>{blob(f.before)}</code>
                          </dd>
                        </div>
                      )}
                      {f.after && (
                        <div className="pair">
                          <dt>이후</dt>
                          <dd>
                            <code>{blob(f.after)}</code>
                          </dd>
                        </div>
                      )}
                    </dl>
                  </details>
                </li>
              );
            })}
          </ul>
          {d.kind === "patch" &&
            (d.diff ? (
              <Diff text={d.diff} />
            ) : (
              <p className="hint">이 페이지에는 diff가 없습니다.</p>
            ))}
        </section>
      )}
      {incoming && (
        <section className="block">
          <div className="card-head">
            <h3>로컬 저장소에 적용</h3>
            {d.kind === "patch" && (
              <div className="seg" role="group" aria-label="적용 방법">
                <button aria-pressed={!term} onClick={() => U(false)}>
                  앱에서 적용
                </button>
                <button aria-pressed={term} onClick={() => U(true)}>
                  터미널 명령
                </button>
              </div>
            )}
          </div>
          <dl className="kv">
            <dt>저장소</dt>
            <dd>{d.root}</dd>
            <dt>브랜치</dt>
            <dd>{d.branch}</dd>
            <dt>보관한 패치</dt>
            <dd>{d.patch || "검사 후 생성"}</dd>
          </dl>
          {term && d.kind === "patch" ? (
            <ol className="steps">
              {checkStep}
              <li>
                <label className="inline">
                  셸
                  <select
                    value={shell}
                    onChange={(e) => {
                      H(e.target.value);
                      V(undefined);
                    }}
                  >
                    <option value="power_shell">PowerShell 5.1+</option>
                    <option value="zsh">zsh</option>
                  </select>
                </label>
                {cmd("check")}
                {cmd("apply")}
              </li>
              {verifyStep(
                "명령을 실행한 뒤 누르면 결과를 검증하고 완료 코드를 만듭니다.",
              )}
              <li>{cmd("review")}</li>
              <li>
                {commitFields}
                {cmd("commit")}
              </li>
            </ol>
          ) : (
            <ol className="steps">
              {checkStep}
              <li>
                <button
                  className={primary("apply")}
                  disabled={d.status !== "checked"}
                  onClick={() =>
                    action(
                      "apply",
                      { three },
                      "인덱스에 적용했습니다. 변경 내용을 검토하세요.",
                    )
                  }
                >
                  인덱스에 적용
                </button>
                <p className="hint">
                  {d.terminal?.imported
                    ? "변경은 스테이징에 남고 VDI 기준이 갱신됩니다."
                    : "변경은 스테이징에 남고 완료 코드가 만들어집니다."}
                </p>
              </li>
              {verifyStep("충돌을 풀었거나 적용이 멈췄을 때 다시 검증합니다.")}
              <li>
                <button onClick={() => staged(0)}>스테이징한 변경 확인</button>
                {review &&
                  (review.text ? (
                    <Diff text={review.text} />
                  ) : (
                    <p className="hint">스테이징한 변경이 없습니다.</p>
                  ))}
                {review && (
                  <Pager
                    page={reviewPage}
                    total={review.pages}
                    more={reviewPage + 1 < review.pages}
                    go={staged}
                    prev="이전 변경"
                    next="다음 변경"
                  />
                )}
              </li>
              <li>
                {commitFields}
                <button
                  disabled={!ready}
                  onClick={() =>
                    action(
                      "git",
                      { action: "commit", message: msg, page: 0 },
                      "로컬 커밋을 만들었습니다.",
                    )
                  }
                >
                  로컬 커밋
                </button>
              </li>
              <li>
                <details>
                  <summary>원격 저장소로 Push</summary>
                  <div className="stack-sm">
                    <p className="hint">
                      대상 {d.upstream || "추적 브랜치 미설정"}
                    </p>
                    <label className="check">
                      <input
                        type="checkbox"
                        checked={push}
                        onChange={(e) => Y(e.target.checked)}
                      />
                      현재 브랜치의 커밋을 설정된 원격 저장소로 보냅니다.
                    </label>
                    <button
                      disabled={!push || !d.upstream}
                      onClick={() =>
                        action(
                          "git",
                          { action: "push", message: "", page: 0 },
                          "Push를 마쳤습니다.",
                        )
                      }
                    >
                      Push 실행
                    </button>
                  </div>
                </details>
              </li>
            </ol>
          )}
        </section>
      )}
      {(incoming || accept) && (
        <details className="more">
          <summary>다른 기기로 전달</summary>
          <div className="stack-sm">{all()}</div>
        </details>
      )}
      <details className="more">
        <summary>패키지 정보</summary>
        <dl className="kv stack-sm">
          {Object.entries({
            "패키지 ID": d.id,
            "보낸 기기": d.sender,
            "받는 기기": d.recipient,
            기준: d.base,
            목표: d.target,
            "본문 SHA-256": d.payload_sha256,
            "확인한 패키지": d.receipt?.package,
            "패키지 크기": `${d.wire_bytes.toLocaleString()}바이트 / 최대 ${d.max_bytes / 1048576} MiB`,
          })
            .filter(([, v]) => v)
            .map(([k, v]) => (
              <div className="pair" key={k}>
                <dt>{k}</dt>
                <dd>
                  <code>{v}</code>
                </dd>
              </div>
            ))}
        </dl>
      </details>
    </article>
  );
}
