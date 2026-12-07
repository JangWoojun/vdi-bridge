import { useEffect, useState } from "react";
import {
  host,
  net,
  useNet,
  type Identity,
  type NetworkInfo,
  type PairInvite,
} from "./Network";
import { bytes, type Diag, type Role, type Run } from "./api";
import { Status } from "./ui";
const roles: Record<Role, [string, string]> = {
  work: [
    "작업용 PC · Git 저장소 있음",
    "패키지를 만들고 받은 변경을 적용합니다.",
  ],
  relay: [
    "중간 전달 PC · Windows 호스트, Git 없음",
    "Mac에서 받은 패치를 VDI PowerShell 명령으로 복사해 넘기는 역할",
  ],
};
export function RoleCard({
  diag,
  choose,
  recheck,
}: {
  diag?: Diag;
  choose: (role: Role) => void;
  recheck: () => void;
}) {
  const git = diag && ("Ok" in diag.git ? diag.git.Ok : diag.git.Err);
  return (
    <section className="card">
      <h2>이 PC의 역할</h2>
      <fieldset className="choice cols" aria-label="이 PC의 역할">
        {(["work", "relay"] as const).map((r) => (
          <label key={r} className="option">
            <input
              type="radio"
              name="role"
              disabled={!diag}
              checked={diag?.role === r}
              onChange={() => choose(r)}
            />
            <span>
              <strong>{roles[r][0]}</strong>
              <small>{roles[r][1]}</small>
            </span>
          </label>
        ))}
      </fieldset>
      {diag?.role === "work" && "Err" in diag.git && (
        <p className="callout warn">
          Git을 찾지 못했습니다. 작업용 PC에는 Git이 필요합니다. {diag.git.Err}
        </p>
      )}
      <details className="more">
        <summary>이 PC 정보</summary>
        <div className="stack-sm">
          <dl className="kv">
            <dt>기기 ID</dt>
            <dd>
              <code>{diag?.device}</code>
            </dd>
            <dt>운영체제</dt>
            <dd>
              {diag?.os} {diag?.arch}
            </dd>
            <dt>Git</dt>
            <dd>{git}</dd>
          </dl>
          <button className="sm" onClick={recheck}>
            다시 확인
          </button>
        </div>
      </details>
    </section>
  );
}
const kinds = {
  tailscale: "Tailscale",
  lan: "사내 LAN",
  loopback: "이 PC 테스트",
};
const rank = { tailscale: 0, lan: 1, loopback: 2 };
export function PrivateNetwork({ run }: { run: Run }) {
  const { info, refresh } = useNet();
  // undefined는 찾는 중, null은 조회 실패다.
  const [network, setNetwork] = useState<NetworkInfo | null>();
  const [pick, B] = useState(""),
    [typed, Y] = useState("");
  const [line, V] = useState(""),
    [addr, A] = useState("");
  const [pin, F] = useState<Identity & { address: string; invited: boolean }>(),
    [confirmed, C] = useState(false),
    [ping, H] = useState("");
  const listener = info?.listener ?? null;
  useEffect(() => {
    let current = true;
    setNetwork(undefined);
    net<NetworkInfo>("info").then(
      (v) => current && setNetwork(v),
      () => current && setNetwork(null),
    );
    return () => {
      current = false;
    };
  }, [listener]);
  const candidates = [...(network?.listen_candidates ?? [])].sort(
    (a, b) => rank[a.kind] - rank[b.kind],
  );
  const bind = typed.trim() || pick || candidates[0]?.address || "";
  const peers = network?.tailscale_peers ?? [];
  function action(op: string, args: Record<string, unknown>, notice: string) {
    run(async () => {
      await net(op, args);
      await refresh();
    }, notice);
  }
  function reset() {
    F(undefined);
    C(false);
  }
  function verify(invite: boolean) {
    run(async () => {
      reset();
      const expected = invite
        ? await net<PairInvite>("parse_pair", { text: line.trim() })
        : undefined;
      const address = expected?.address ?? addr.trim();
      const actual = await net<Identity>("probe", { address });
      if (
        expected &&
        (expected.device !== actual.device ||
          expected.fingerprint !== actual.fingerprint)
      )
        throw Error(
          "상대 PC의 실제 지문이 접속 정보와 다릅니다. 상대에게 접속 정보를 다시 받으세요.",
        );
      F({ ...actual, address, invited: invite });
    });
  }
  return (
    <section className="card">
      <div className="stack-xs">
        <h2>사설망 연결 (선택)</h2>
        <p className="hint">
          Mac과 Windows 호스트가 같은 사내망이나 Tailscale에 있을 때만
          사용합니다. 복붙이나 파일 저장만 쓰면 건드리지 않아도 됩니다.
        </p>
      </div>
      <div className="stack-sm">
        <div className="card-head">
          <h3>이 PC에서 받기</h3>
          {listener ? (
            <Status s="complete" label={`수신 중 · ${listener}`} />
          ) : (
            <Status s="off" label="수신 꺼짐" />
          )}
        </div>
        {listener ? (
          <>
            <div className="actions">
              <button
                className="primary"
                onClick={() =>
                  run(async () => {
                    await net("copy_pair");
                  }, "내 접속 정보를 복사했습니다. 상대 PC에 붙여 넣으세요.")
                }
              >
                내 접속 정보 1줄 복사
              </button>
              <button onClick={() => action("stop", {}, "수신을 껐습니다.")}>
                수신 중지
              </button>
            </div>
          </>
        ) : (
          <>
            {network === undefined ? (
              <p className="hint">이 PC의 주소를 찾는 중입니다.</p>
            ) : candidates.length ? (
              <fieldset className="choice cols" aria-label="받을 주소">
                {candidates.map((c) => (
                  <label key={c.address} className="option">
                    <input
                      type="radio"
                      name="bind"
                      checked={!typed.trim() && bind === c.address}
                      onChange={() => {
                        B(c.address);
                        Y("");
                      }}
                    />
                    <span>
                      <strong>{kinds[c.kind]}</strong>
                      <small>
                        <code>{c.address}</code>
                      </small>
                    </span>
                  </label>
                ))}
              </fieldset>
            ) : (
              <p className="hint">주소를 찾지 못했습니다. 직접 입력하세요.</p>
            )}
            {network && !candidates.some((c) => c.kind === "tailscale") && (
              <p className="hint">
                Tailscale을 켜면 Tailscale 주소도 나타납니다.
              </p>
            )}
            <details>
              <summary>주소 직접 입력</summary>
              <div className="stack-sm">
                <label>
                  받을 IP와 포트
                  <input
                    className="mono"
                    placeholder="192.168.0.10:47321"
                    value={typed}
                    onChange={(e) => Y(e.target.value)}
                  />
                </label>
              </div>
            </details>
            <button
              className="primary"
              disabled={!bind}
              onClick={() =>
                action("start", { address: bind }, "수신을 시작했습니다.")
              }
            >
              수신 시작
            </button>
          </>
        )}
      </div>
      <div className="block">
        <h3>상대 PC 등록 (페어링)</h3>
        <p className="hint">
          양쪽에서 수신을 켜고 서로의 접속 정보를 붙여 넣습니다.
        </p>
        <div className="field-row">
          <label>
            상대 접속 정보 1줄 붙여넣기
            <input
              className="mono"
              placeholder="VDIBRIDGE-PAIR/1 address=… device=… fingerprint=…"
              value={line}
              onChange={(e) => {
                V(e.target.value);
                reset();
              }}
            />
          </label>
          <button disabled={!line.trim()} onClick={() => verify(true)}>
            접속 확인
          </button>
        </div>
        <details>
          <summary>
            접속 정보 없이 주소로 등록
            {peers.length > 0 && (
              <span className="hint"> · Tailscale 기기 {peers.length}대</span>
            )}
          </summary>
          <div className="stack-sm">
            {peers.length > 0 && (
              <div className="actions" role="group" aria-label="Tailscale 기기">
                {peers.map((p) => (
                  <button
                    key={p.address}
                    className="ghost sm"
                    aria-pressed={addr === p.address}
                    onClick={() => {
                      A(p.address);
                      reset();
                    }}
                  >
                    {p.name}
                    {!p.online && " (오프라인)"}
                  </button>
                ))}
              </div>
            )}
            <div className="field-row">
              <label>
                상대 IP와 포트
                <input
                  className="mono"
                  placeholder="100.88.12.4:47321"
                  value={addr}
                  onChange={(e) => {
                    A(e.target.value);
                    reset();
                  }}
                />
              </label>
              <button disabled={!addr.trim()} onClick={() => verify(false)}>
                접속 확인
              </button>
            </div>
          </div>
        </details>
        {pin && (
          <div className="stack-sm">
            {pin.invited ? (
              <Status s="complete" label="접속 정보와 실제 지문이 같습니다" />
            ) : (
              <p className="hint">상대 화면의 지문과 끝까지 대조하세요.</p>
            )}
            <pre className="code fingerprint">{pin.fingerprint}</pre>
            <label className="check">
              <input
                type="checkbox"
                checked={confirmed}
                onChange={(e) => C(e.target.checked)}
              />
              {pin.invited
                ? "상대에게 직접 받은 접속 정보이고 상대 화면의 지문과 같습니다."
                : "상대 화면의 공개키 지문과 모든 문자가 일치합니다."}
            </label>
            <button
              className="primary"
              disabled={!confirmed}
              onClick={() =>
                run(async () => {
                  await net("pair", {
                    address: pin.address,
                    device: pin.device,
                    fingerprint: pin.fingerprint,
                  });
                  reset();
                  V("");
                  A("");
                  await refresh();
                }, "등록했습니다. 상대 PC에서도 내 접속 정보를 등록하세요.")
              }
            >
              지문 승인
            </button>
          </div>
        )}
      </div>
      <div className="block">
        <h3>등록한 PC</h3>
        {info?.peers.length ? (
          <ul className="peers">
            {info.peers.map(([id, address]) => (
              <li key={id}>
                <span>
                  <strong>{host(address)}</strong>
                  <code>
                    {address} · {id.slice(0, 8)}
                  </code>
                </span>
                {ping === id && <Status s="complete" label="연결됨" />}
                <span className="tools">
                  <button
                    className="sm"
                    onClick={() =>
                      run(async () => {
                        H("");
                        await net("ping", { peer: id });
                        H(id);
                      }, "상대 PC와 상호 인증을 확인했습니다.")
                    }
                  >
                    연결 확인
                  </button>
                  <button
                    className="ghost sm danger"
                    onClick={() =>
                      action("unpair", { peer: id }, "등록을 해제했습니다.")
                    }
                  >
                    해제
                  </button>
                </span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="hint">등록한 PC가 없습니다.</p>
        )}
      </div>
      <details className="more">
        <summary>내 기기 지문과 인증 정보</summary>
        <dl className="kv stack-sm">
          <dt>지문</dt>
          <dd>
            <code>{info?.fingerprint}</code>
          </dd>
          <dt>프로토콜</dt>
          <dd>TLS 1.3 / Ed25519</dd>
          <dt>키 보관</dt>
          <dd>
            {info?.vault === "vault"
              ? "OS 보안 저장소"
              : info?.vault === "dpapi"
                ? "Windows 계정으로 암호화한 키 파일"
                : "소유자 전용 로컬 키 파일"}
          </dd>
        </dl>
      </details>
    </section>
  );
}
export function Storage({ run }: { run: Run }) {
  const { info, refresh } = useNet();
  const [days, D] = useState(""),
    [mib, M] = useState(""),
    [result, R] = useState(""),
    [sure, Q] = useState(false);
  const [rules, setRules] = useState<string>();
  function action(op: string, args: Record<string, unknown>, notice?: string) {
    run(async () => {
      await net(op, args);
      await refresh();
    }, notice);
  }
  return (
    <section className="card">
      <h2>저장 위치와 고급 설정</h2>
      <div className="stack-sm">
        <h3>받은 편지함 위치</h3>
        <p className="hint">
          파일 공유로 받은 일반 파일이 저장되는 폴더입니다. 프로젝트 파일을
          덮어쓰지 않습니다.
        </p>
        <code className="hint">{info?.inbox}</code>
        <div className="actions">
          <button onClick={() => action("reveal", {})}>열기</button>
          <button onClick={() => action("storage", {})}>위치 변경</button>
          <button
            className="ghost sm"
            onClick={() =>
              action("default_storage", {}, "기본 위치로 되돌렸습니다.")
            }
          >
            기본 위치로
          </button>
        </div>
      </div>
      <details className="more">
        <summary>자동 제외 파일 필터</summary>
        <div className="stack-sm">
          <p className="hint">
            <code>.env</code>, <code>*.pem</code>, <code>node_modules</code>처럼
            실수로 보내면 안 되는 비밀키·임시 파일 필터입니다. 기본값이 이미
            적용되어 있습니다.
          </p>
          <label>
            파일 공유에서 뺄 이름
            <textarea
              className="mono"
              value={rules ?? info?.excludes.join("\n") ?? ""}
              onChange={(e) => setRules(e.target.value)}
            />
            <span className="hint">
              한 줄에 하나씩, *.pem처럼 *를 쓸 수 있습니다.
            </span>
          </label>
          <button
            disabled={rules === undefined}
            onClick={() =>
              action(
                "excludes",
                { rules: rules?.split("\n").filter(Boolean) },
                "제외 필터를 저장했습니다.",
              )
            }
          >
            필터 저장
          </button>
        </div>
      </details>
      <details className="more">
        <summary>보관 기간·용량 정리</summary>
        <div className="stack-sm">
          <p className="hint">
            기간이나 용량을 넘으면 오래된 것부터 지웁니다. 진행 중인 항목은
            남깁니다.
          </p>
          <div className="grid2">
            <label>
              보관 기간 (일)
              <input
                type="number"
                min={1}
                max={3650}
                value={days || info?.days || ""}
                onChange={(e) => D(e.target.value)}
              />
            </label>
            <label>
              보관 용량 (MiB)
              <input
                type="number"
                min={1}
                value={mib || info?.mib || ""}
                onChange={(e) => M(e.target.value)}
              />
            </label>
          </div>
          <button
            onClick={() =>
              action(
                "retention",
                {
                  days: Number(days || info?.days),
                  mib: Number(mib || info?.mib),
                },
                "보관 기준을 저장했습니다.",
              )
            }
          >
            기준 저장
          </button>
          <div className="stack-sm danger-zone">
            <label className="check">
              <input
                type="checkbox"
                checked={sure}
                onChange={(e) => Q(e.target.checked)}
              />
              저장한 기준으로 지금 정리합니다.
            </label>
            <div className="actions">
              <button
                className="danger"
                disabled={!sure}
                onClick={() =>
                  run(async () => {
                    const r = await net<{ freed: number; over: number }>(
                      "cleanup",
                    );
                    R(
                      `${bytes(r.freed)}를 정리했습니다.` +
                        (r.over
                          ? ` 보호 중인 항목 때문에 ${bytes(r.over)}가 한도를 넘습니다.`
                          : ""),
                    );
                    Q(false);
                    await refresh();
                  })
                }
              >
                지금 정리
              </button>
              {result && <span className="hint">{result}</span>}
            </div>
          </div>
        </div>
      </details>
    </section>
  );
}
