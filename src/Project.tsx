import { host, net, useNet } from "./Network";
import { useState } from "react";
import {
  envs,
  methods,
  op,
  ranges,
  summary,
  type DeliveryMode,
  type Link,
  type ProjectSettings,
  type Run,
  type TargetEnv,
} from "./api";
import { Flow, Pager } from "./ui";
const scopes: Record<string, string> = {
  since_sync: "지난번 이후 바뀐 파일만 보냅니다. 평소에는 이것을 고르세요.",
  working_tree: "커밋하지 않은 수정까지 보냅니다.",
  staged: "git add로 골라 둔 변경만 보냅니다.",
  commit_range: "이미 커밋한 작업을 커밋 범위로 보냅니다.",
};
const lines = (s: string) => s.split("\n").filter(Boolean);
const toggle = (s: string, p: string) => {
  const l = lines(s);
  return (l.includes(p) ? l.filter((x) => x !== p) : [...l, p]).join("\n");
};
// 연결할 때와 프로젝트 화면에서 같은 선택지를 쓴다.
function SettingsFields({
  name,
  value,
  change,
}: {
  name: string;
  value: ProjectSettings;
  change: (change: Partial<ProjectSettings>) => void;
}) {
  const { info } = useNet();
  const missing =
    value.relay_peer && !info?.peers.some(([id]) => id === value.relay_peer);
  return (
    <>
      <fieldset className="choice cols">
        <legend>상대 환경</legend>
        {(Object.keys(envs) as TargetEnv[]).map((k) => (
          <label key={k} className="option">
            <input
              type="radio"
              name={`${name}-env`}
              checked={value.target_env === k}
              onChange={() => change({ target_env: k })}
            />
            <span>
              <strong>{envs[k][0]}</strong>
              <small>{envs[k][1]}</small>
            </span>
          </label>
        ))}
      </fieldset>
      <fieldset className="choice cols">
        <legend>전달 방법</legend>
        {(Object.keys(methods) as DeliveryMode[]).map((k) => (
          <label key={k} className="option">
            <input
              type="radio"
              name={`${name}-mode`}
              checked={value.delivery_mode === k}
              onChange={() => change({ delivery_mode: k })}
            />
            <span>
              <strong>{methods[k][0]}</strong>
              <small>{methods[k][1]}</small>
            </span>
          </label>
        ))}
      </fieldset>
      {value.delivery_mode === "private" && (
        <label className="inline">
          {value.target_env === "vdi_terminal"
            ? "거쳐 갈 Windows 호스트"
            : "보낼 상대 PC"}
          <select
            value={value.relay_peer ?? ""}
            onChange={(e) => change({ relay_peer: e.target.value || null })}
          >
            <option value="">
              {info?.peers.length ? "자동 선택" : "등록한 PC 없음"}
            </option>
            {missing && (
              <option value={value.relay_peer!}>등록이 해제된 PC</option>
            )}
            {info?.peers.map(([id, address]) => (
              <option key={id} value={id}>
                {address}
              </option>
            ))}
          </select>
          {!info?.peers.length && (
            <span className="hint">
              기기·설정의 사설망 연결에서 상대 PC를 먼저 등록하세요.
            </span>
          )}
        </label>
      )}
    </>
  );
}
type Folder = { root: string; hash: string; tree?: string };
export function Connection({
  run,
  connected,
  first,
}: {
  run: Run;
  connected: (link: [string, string]) => Promise<void>;
  first: boolean;
}) {
  const [settings, S] = useState<ProjectSettings>({
    target_env: "vdi_terminal",
    delivery_mode: "clipboard",
    relay_peer: null,
  });
  const [omit, U] = useState("");
  const [folder, setFolder] = useState<Folder>();
  const [contact, setContact] = useState("");
  const [project, P] = useState(""),
    [peer, D] = useState(""),
    [expected, H] = useState(""),
    [authority, A] = useState("");
  const vdi = settings.target_env === "vdi_terminal";
  const body = (
    <>
      <details className="note">
        <summary>처음 코드를 맞추는 법(초기 이관)</summary>
        <p className="hint">
          VDI에 이미 소스가 있다면 최초 1회만 허용된 경로로 소스를 맞춰 놓은 뒤
          기준을 연결하세요. Git 커밋 이력은 달라도 파일 내용만 같으면
          연결됩니다.
        </p>
      </details>
      <ol className="steps">
        <li>
          <strong>상대 환경과 전달 방법 고르기</strong>
          <SettingsFields
            name="connect"
            value={settings}
            change={(c) => S({ ...settings, ...c })}
          />
        </li>
        <li>
          <strong>이 PC의 저장소 고르기</strong>
          <details>
            <summary>LFS나 서브모듈이 있으면 제외할 경로 적기</summary>
            <div className="stack-sm">
              <label>
                양쪽에서 제외할 경로
                <textarea
                  className="mono"
                  value={omit}
                  onChange={(e) => {
                    U(e.target.value);
                    setFolder(undefined);
                  }}
                />
                <span className="hint">한 줄에 한 경로씩 적습니다.</span>
              </label>
            </div>
          </details>
          <button
            className={folder ? undefined : "primary"}
            onClick={() =>
              run(async () => {
                const f = await op<Folder>("folder", { omit: lines(omit) });
                setFolder(f);
                P(
                  (p) => p || f.root.split(/[\\/]/).filter(Boolean).pop() || "",
                );
              })
            }
          >
            {folder ? "저장소 다시 선택" : "로컬 저장소 선택"}
          </button>
          {folder && (
            <>
              <dl className="kv">
                <dt>저장소</dt>
                <dd>{folder.root}</dd>
              </dl>
              <label>
                프로젝트 이름
                <input value={project} onChange={(e) => P(e.target.value)} />
              </label>
            </>
          )}
        </li>
        <li>
          <strong>
            {vdi ? "VDI 기준 확인 후 연결" : "연결 정보를 맞바꾼 뒤 연결"}
          </strong>
          {folder ? (
            <>
              <Flow
                steps={
                  vdi
                    ? [
                        "VDI 기준 확인 PowerShell 명령 복사",
                        "VDI 저장소 폴더의 PowerShell에 붙여넣어 실행",
                        "출력된 1줄을 아래에 붙여넣기",
                      ]
                    : [
                        "내 연결 정보 1줄 복사",
                        "상대 앱의 프로젝트 연결에 붙여넣기",
                        "상대가 보낸 1줄을 아래에 붙여넣기",
                      ]
                }
              />
              <button
                onClick={() =>
                  run(
                    async () => {
                      await op("contact_copy", { project, powershell: vdi });
                    },
                    vdi
                      ? "명령을 복사했습니다. VDI 저장소 폴더의 PowerShell에 붙여넣어 실행하세요."
                      : "연결 정보를 복사했습니다. 상대 앱의 프로젝트 연결에 붙여 넣으세요.",
                  )
                }
              >
                {vdi
                  ? "VDI 기준 확인 PowerShell 명령 복사"
                  : "내 연결 정보 1줄 복사"}
              </button>
              <label>
                {vdi
                  ? "VDI에서 출력된 1줄 붙여넣기"
                  : "상대 연결 정보 1줄 붙여넣기"}
                <textarea
                  className="mono"
                  rows={2}
                  value={contact}
                  onChange={(e) => setContact(e.target.value)}
                  placeholder="VDIBRIDGE-LINK/1 …"
                />
              </label>
              <button
                disabled={!contact.trim()}
                onClick={() =>
                  run(async () => {
                    const result = await op<{
                      contact: {
                        project: string;
                        device: string;
                        hash: string | null;
                        tree: string;
                        omit: string[];
                      };
                      folder: Folder;
                    }>("contact_read", { text: contact });
                    const c = result.contact;
                    P(c.project);
                    D(c.device);
                    H(c.hash || "tree:" + c.tree);
                    U(c.omit.join("\n"));
                    setFolder(result.folder);
                    // 붙여 넣은 한 줄의 종류가 실제 상대 환경이다.
                    S((s) => ({
                      ...s,
                      target_env: c.hash ? "app" : "vdi_terminal",
                    }));
                  }, "불러왔습니다. 기준 비교 후 연결을 누르세요.")
                }
              >
                불러오기
              </button>
              <details>
                <summary>
                  세부 정보
                  <span className="hint">
                    {peer && expected ? " · 불러옴" : " · 직접 입력"}
                  </span>
                </summary>
                <div className="stack-sm">
                  <label>
                    상대 기기 ID
                    <input
                      className="mono"
                      value={peer}
                      onChange={(e) => D(e.target.value.trim())}
                    />
                  </label>
                  <label>
                    상대 기준 해시
                    <input
                      className="mono"
                      value={expected}
                      onChange={(e) => H(e.target.value.trim())}
                    />
                  </label>
                  <label>
                    원본 저장소 (선택)
                    <input
                      placeholder="사내 GitLab"
                      value={authority}
                      onChange={(e) => A(e.target.value)}
                    />
                  </label>
                </div>
              </details>
              <button
                className="primary"
                disabled={!project.trim() || !peer || !expected}
                onClick={() =>
                  run(async () => {
                    await op("connect", {
                      project,
                      peer,
                      authority,
                      expected,
                      ...settings,
                    });
                    setFolder(undefined);
                    setContact("");
                    await connected([project, peer]);
                  }, "연결했습니다. 이제 이 프로젝트로 보낼 수 있습니다.")
                }
              >
                기준 비교 후 연결
              </button>
            </>
          ) : (
            <p className="hint">저장소를 고르면 이어서 진행할 수 있습니다.</p>
          )}
        </li>
      </ol>
    </>
  );
  return (
    <section className="card" id="connect">
      {first ? (
        <>
          <h2>프로젝트 연결</h2>
          {body}
        </>
      ) : (
        <details>
          <summary>다른 프로젝트 연결</summary>
          <div className="stack-sm">{body}</div>
        </details>
      )}
    </section>
  );
}
type Send = "terminal" | "clipboard" | "file" | "private" | "none";
export function Project({
  link,
  os,
  refresh,
  run,
  open,
  inbox,
}: {
  link: Link;
  os?: string;
  refresh: () => Promise<void>;
  run: Run;
  open: (id: string) => Promise<void>;
  inbox: () => void;
}) {
  const { info, peer: chosen } = useNet();
  const [editing, setEditing] = useState(false);
  const [range, R] = useState("since_sync"),
    [kind, K] = useState("patch"),
    [from, F] = useState(""),
    [to, T] = useState("HEAD");
  const [back, setBack] = useState("since_sync"),
    [backFrom, BF] = useState(""),
    [backTo, BT] = useState("HEAD");
  const [include, I] = useState(""),
    [exclude, E] = useState(""),
    [fresh, N] = useState("");
  const [paths, P] = useState<string[]>([]),
    [offset, O] = useState(0);
  const vdi = link.target_env === "vdi_terminal";
  const here = os === "macos" ? "Mac" : "이 PC";
  const paired = (id: string) => !!info?.peers.some(([p]) => p === id);
  // 지정한 전달 기기가 등록 해제됐으면 다른 기기로 몰래 보내지 않는다.
  const target = link.relay_peer
    ? paired(link.relay_peer)
      ? link.relay_peer
      : ""
    : paired(link.peer)
      ? link.peer
      : chosen;
  const name =
    host(info?.peers.find(([id]) => id === target)?.[1] ?? "") ||
    (vdi ? "호스트" : "상대 PC");
  const send: Send =
    kind === "files" || link.delivery_mode === "file"
      ? "file"
      : link.delivery_mode === "private"
        ? target
          ? "private"
          : "none"
        : vdi && link.terminal
          ? "terminal"
          : "clipboard";
  const flow: Record<Send, string[]> = {
    terminal: [
      "패키지 만들고 VDI 적용 명령 복사",
      "VDI 저장소의 PowerShell에 붙여넣어 실행",
      "출력된 완료 코드를 받은 항목에 붙여넣기",
    ],
    clipboard: [
      "패키지 만들고 코드 복사",
      "상대 앱의 받은 항목에 붙여넣기",
      "돌아온 완료 코드를 받은 항목에서 반영",
    ],
    file: [
      ".vdibridge 파일로 저장",
      `메신저·메일·공유폴더로 ${vdi ? "호스트" : "상대"}에게 넘기기`,
      vdi
        ? "호스트 앱에서 열어 VDI 적용 명령 복사"
        : "상대 앱에서 열어 검사하고 적용",
    ],
    private: [
      `패키지 만들어 ${name}에 보내기`,
      vdi ? "호스트 앱에서 VDI 적용 명령 복사" : "상대 앱에서 검사하고 적용",
      vdi
        ? "VDI에서 나온 완료 코드를 받은 항목에 붙여넣기"
        : "돌아온 완료 코드를 받은 항목에서 반영",
    ],
    none: [
      "패키지 만들기",
      "기기·설정에서 보낼 PC 등록",
      "받은 항목에서 기기로 전송",
    ],
  };
  const cta: Record<Send, string> = {
    terminal: "패키지 만들고 VDI 적용 명령 복사",
    clipboard: "패키지 만들고 코드 복사",
    file:
      kind === "files"
        ? "파일 묶음 만들고 파일로 저장"
        : "패키지 만들고 파일로 저장",
    private: `패키지 만들어 ${name}에 보내기`,
    none: "패키지 만들기",
  };
  const done: Record<Send, string> = {
    terminal:
      "VDI 적용 명령을 복사했습니다. VDI 저장소의 PowerShell에 붙여넣어 실행하세요.",
    clipboard: "코드를 복사했습니다. 상대 앱의 받은 항목에 붙여 넣으세요.",
    file: "패키지를 .vdibridge 파일로 저장했습니다.",
    private: `${name}에 보냈습니다.`,
    none: "패키지를 만들었습니다. 받은 항목에서 전달 방법을 고르세요.",
  };
  const allowNew = ["working_tree", "since_sync"].includes(range);
  const picked =
    (
      [
        ["포함", include],
        ["제외", exclude],
        ["새 파일", allowNew ? fresh : ""],
      ] as const
    )
      .map(([k, v]) => [k, lines(v).length] as const)
      .filter(([, n]) => n)
      .map(([k, n]) => `${k} ${n}`)
      .join(" · ") || "전체 범위";
  function save(change: Partial<ProjectSettings>) {
    run(async () => {
      const { project, peer, target_env, delivery_mode, relay_peer } = link;
      await op("project_settings", {
        project,
        peer,
        target_env,
        delivery_mode,
        relay_peer,
        ...change,
      });
      await refresh();
    }, "이 프로젝트 설정을 저장했습니다.");
  }
  function files(off: number) {
    run(async () => {
      P(
        await op("paths", {
          project: link.project,
          peer: link.peer,
          offset: off,
        }),
      );
      O(off);
    });
  }
  return (
    <div className="stack">
      <section className="card">
        <div className="card-head">
          <div className="title">
            <div>
              <h2>{link.project}</h2>
              <span className="badge">{summary(link)}</span>
            </div>
            <p className="meta">
              {link.root}
              {link.authority && ` · ${link.authority}`}
            </p>
          </div>
          <button
            className="sm"
            aria-expanded={editing}
            onClick={() => setEditing(!editing)}
          >
            {editing ? "설정 닫기" : "이 프로젝트 설정 바꾸기"}
          </button>
        </div>
        {editing && (
          <div className="stack-sm">
            <SettingsFields name="project" value={link} change={save} />
            <dl className="kv">
              <dt>상대 기기 ID</dt>
              <dd>
                <code>{link.peer}</code>
              </dd>
              <dt>기준 해시</dt>
              <dd>
                <code>{link.baseline}</code>
              </dd>
            </dl>
          </div>
        )}
      </section>
      <div className="lanes">
        <section className="card">
          <h2>{vdi ? `${here} → VDI 보내기` : "상대 앱으로 보내기"}</h2>
          <Flow title="다음 순서" steps={flow[send]} />
          <fieldset className="choice">
            <legend>변경 범위</legend>
            {Object.entries(ranges).map(([k, v]) => (
              <label key={k} className="option">
                <input
                  type="radio"
                  name="range"
                  checked={range === k}
                  onChange={() => R(k)}
                />
                <span>
                  <strong>{v}</strong>
                  <small>{scopes[k]}</small>
                </span>
              </label>
            ))}
          </fieldset>
          {range === "commit_range" && (
            <div className="grid2">
              <label>
                시작 커밋
                <input
                  className="mono"
                  value={from}
                  onChange={(e) => F(e.target.value)}
                />
              </label>
              <label>
                마지막 커밋
                <input
                  className="mono"
                  value={to}
                  onChange={(e) => T(e.target.value)}
                />
              </label>
            </div>
          )}
          <details>
            <summary>
              세부 옵션{" "}
              <span className="hint">
                {kind === "patch" ? "Git 패치" : "일반 파일 묶음"} · {picked}
              </span>
            </summary>
            <div className="stack-sm">
              <fieldset className="choice inline">
                <legend>패키지 종류</legend>
                <label className="check">
                  <input
                    type="radio"
                    name="kind"
                    checked={kind === "patch"}
                    onChange={() => K("patch")}
                  />
                  Git 패치
                </label>
                <label className="check">
                  <input
                    type="radio"
                    name="kind"
                    checked={kind === "files"}
                    onChange={() => K("files")}
                  />
                  일반 파일 묶음
                </label>
              </fieldset>
              <label>
                포함할 경로
                <textarea
                  className="mono"
                  value={include}
                  onChange={(e) => I(e.target.value)}
                />
                <span className="hint">
                  한 줄에 한 파일씩 적습니다. 비워 두면 범위 전체를 보냅니다.
                </span>
              </label>
              <label>
                제외할 경로
                <textarea
                  className="mono"
                  value={exclude}
                  onChange={(e) => E(e.target.value)}
                />
              </label>
              {allowNew && (
                <label>
                  포함할 새 파일
                  <textarea
                    className="mono"
                    value={fresh}
                    onChange={(e) => N(e.target.value)}
                  />
                </label>
              )}
            </div>
          </details>
          {send === "none" && (
            <p className="hint">
              {link.relay_peer
                ? "지정한 전달 PC가 등록 해제됐습니다. 설정에서 다시 고르세요."
                : "사설망으로 보낼 PC를 기기·설정에서 먼저 등록하세요."}
            </p>
          )}
          <button
            className="primary"
            onClick={() =>
              run(async () => {
                const id = await op<string>("export", {
                  spec: {
                    project: link.project,
                    peer: link.peer,
                    range,
                    kind,
                    from,
                    to,
                    selection: {
                      include: lines(include),
                      exclude: lines(exclude),
                      new_files: lines(fresh),
                    },
                  },
                });
                try {
                  if (send === "file") await op("save", { id });
                  else if (send === "private")
                    await net("packet", { id, peer: target });
                  else if (send === "terminal")
                    await op("terminal_command", {
                      id,
                      action: "apply",
                      message: "",
                    });
                  else if (send === "clipboard")
                    await op("copy", { id, split: false, index: 0 });
                } finally {
                  await open(id);
                }
              }, done[send])
            }
          >
            {cta[send]}
          </button>
        </section>
        {vdi && (
          <section className="card back">
            <h2>VDI 변경 확인 · 가져오기</h2>
            {!link.terminal && (
              <p className="callout warn">
                앱 연결 정보로 연결한 프로젝트라 PowerShell 명령을 만들 수
                없습니다. ‘VDI에 앱 없음’으로 다시 연결하세요.
              </p>
            )}
            <ol className="steps">
              <li>
                <strong>VDI가 바뀌었는지 확인</strong>
                <p className="hint">
                  SYNCED면 같고, DRIFTED면 바뀐 파일이 나옵니다.
                </p>
                <button
                  disabled={!link.terminal}
                  onClick={() =>
                    run(async () => {
                      await op("terminal_status", {
                        project: link.project,
                        peer: link.peer,
                      });
                    }, "명령을 복사했습니다. VDI 저장소의 PowerShell에서 실행하세요.")
                  }
                >
                  VDI 기준 확인 PowerShell 명령 복사
                </button>
              </li>
              <li>
                <strong>바뀐 부분 내보내기</strong>
                <label className="inline">
                  가져올 범위
                  <select
                    value={back}
                    onChange={(e) => setBack(e.target.value)}
                  >
                    {Object.entries(ranges).map(([k, v]) => (
                      <option key={k} value={k}>
                        {v}
                      </option>
                    ))}
                  </select>
                </label>
                {back === "commit_range" && (
                  <div className="grid2">
                    <label>
                      시작 커밋
                      <input
                        className="mono"
                        value={backFrom}
                        onChange={(e) => BF(e.target.value)}
                      />
                    </label>
                    <label>
                      마지막 커밋
                      <input
                        className="mono"
                        value={backTo}
                        onChange={(e) => BT(e.target.value)}
                      />
                    </label>
                  </div>
                )}
                <p className="hint">
                  새 파일은 VDI에서 먼저 git add로 고르세요.
                </p>
                <button
                  disabled={!link.terminal}
                  onClick={() =>
                    run(async () => {
                      await op("terminal_export", {
                        project: link.project,
                        peer: link.peer,
                        range: back,
                        from: backFrom,
                        to: backTo,
                      });
                    }, "VDI 변경분 내보내기 명령을 복사했습니다. VDI에서 실행하세요.")
                  }
                >
                  VDI 변경분 내보내기 PowerShell 명령 복사
                </button>
              </li>
              <li>
                <strong>나온 1줄을 받은 항목에 붙여넣기</strong>
                <button onClick={inbox}>받은 항목 열기</button>
              </li>
            </ol>
          </section>
        )}
        <section className="card">
          <div className="card-head">
            <h2>파일 목록</h2>
            <button className="sm" onClick={() => files(0)}>
              목록 읽기
            </button>
          </div>
          {paths.length ? (
            <div className="scroll">
              {paths.map((p) => (
                <div key={p} className="path">
                  <code>{p}</code>
                  <span className="tools">
                    <button
                      className="ghost sm"
                      aria-pressed={lines(include).includes(p)}
                      onClick={() => I(toggle(include, p))}
                    >
                      포함
                    </button>
                    <button
                      className="ghost sm"
                      aria-pressed={lines(exclude).includes(p)}
                      onClick={() => E(toggle(exclude, p))}
                    >
                      제외
                    </button>
                    {allowNew && (
                      <button
                        className="ghost sm"
                        aria-pressed={lines(fresh).includes(p)}
                        onClick={() => N(toggle(fresh, p))}
                      >
                        새 파일
                      </button>
                    )}
                  </span>
                </div>
              ))}
            </div>
          ) : (
            <p className="hint">목록을 읽어 보낼 파일을 고를 수 있습니다.</p>
          )}
          <Pager
            page={offset / 50}
            more={paths.length >= 50}
            go={(n) => files(n * 50)}
          />
        </section>
      </div>
    </div>
  );
}
