import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Job = {
  id: string;
  peer: string;
  direction: string;
  status: string;
  detail: string;
  first?: string;
  skipped: number;
  count: number;
};
export type Identity = { device: string; fingerprint: string };
export type PairInvite = Identity & { address: string };
export type NetworkInfo = {
  listen_candidates: {
    label: string;
    address: string;
    kind: "tailscale" | "lan" | "loopback";
  }[];
  tailscale_peers: { name: string; address: string; online: boolean }[];
  pair_invite: string | null;
};
type Overview = {
  fingerprint: string;
  excludes: string[];
  device: string;
  listener: string | null;
  vault: string;
  peers: [string, string][];
  jobs: Job[];
  shares: [string, string][];
  selected: string[];
  count: number;
  inbox: string;
  days: number;
  mib: number;
};
// 주소에서 포트와 tailnet 도메인을 떼어 화면에 짧게 보여 준다.
export const host = (address: string) =>
  address.replace(/:\d+$/, "").replace(/\.[^.]+\.ts\.net$/, "");
export const net = <T,>(op: string, fields: Record<string, unknown> = {}) =>
  invoke<T>("network", { request: { op, ...fields } });
type NetworkState = {
  info?: Overview;
  peer: string;
  choose: (id: string) => void;
  refresh: () => Promise<void>;
  page: number;
  setPage: (p: number) => void;
  error: string;
  dismiss: () => void;
};
const Context = createContext<NetworkState | null>(null);
export const useNet = () => useContext(Context)!;
export function NetworkProvider({ children }: { children: ReactNode }) {
  const [info, I] = useState<Overview>(),
    [chosen, C] = useState(""),
    [page, P] = useState(0),
    [error, E] = useState("");
  const version = useRef(0);
  const refresh = useCallback(async () => {
    const serial = ++version.current;
    const data = await net<Overview>("overview", { page });
    if (serial === version.current) I(data);
  }, [page]);
  useEffect(() => {
    if (!isTauri()) return;
    let live = true;
    const off = listen<{
      refresh?: boolean;
      error?: string;
    }>("network-update", ({ payload: v }) => {
      if (!live) return;
      if (v.error) E(v.error);
      if (v.refresh) void refresh().catch((e) => E(String(e)));
    });
    void refresh().catch((e) => E(String(e)));
    return () => {
      live = false;
      void off.then((f) => f());
    };
  }, [refresh]);
  const peer = info?.peers.some(([id]) => id === chosen)
    ? chosen
    : info?.peers[0]?.[0] || "";
  return (
    <Context.Provider
      value={{
        info,
        peer,
        choose: C,
        refresh,
        page,
        setPage: P,
        error,
        dismiss: () => E(""),
      }}
    >
      {children}
    </Context.Provider>
  );
}
export function PeerSelect({
  value,
  onChoose,
}: { value?: string; onChoose?: (id: string) => void } = {}) {
  const { info, peer, choose } = useNet();
  return (
    <label>
      상대 기기
      <select
        value={value ?? peer}
        onChange={(e) => (onChoose ?? choose)(e.target.value)}
        disabled={!info?.peers.length}
      >
        {(!info?.peers.length || value === "") && (
          <option value="">
            {info?.peers.length ? "보낼 PC 선택" : "등록한 PC 없음"}
          </option>
        )}
        {info?.peers.map(([id, address]) => (
          <option key={id} value={id}>
            {address} ({id.slice(0, 8)})
          </option>
        ))}
      </select>
    </label>
  );
}
