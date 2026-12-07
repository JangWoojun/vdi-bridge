// 서명 키와 저장소는 촬영용 브라우저에 전달하지 않는다.
export function session({
  info,
  details,
  history,
  links,
  ids,
  root,
  job,
  emit,
  windows,
}) {
  const split = new URLSearchParams(location.search).has("split");
  const trace = window.demoTrace;
  if (!trace) return null;
  const read = (line) => JSON.parse(line.slice(line.indexOf(" ") + 1));
  const contact = read(trace.link.output),
    ack = read(trace.apply.output),
    reverse = read(trace.reverse.output);
  const cfg = JSON.parse(
    new TextDecoder().decode(
      Uint8Array.from(
        atob(trace.apply.script.match(/FromBase64String\('([^']+)'\)/)[1]),
        (c) => c.charCodeAt(0),
      ),
    ),
  );
  const scene = Number(new URLSearchParams(location.search).get("scene"));
  let connected =
    scene === 1
      ? null
      : {
          target_env: "vdi_terminal",
          delivery_mode: "private",
          relay_peer: info.peers[0][0],
        };
  const receivedFiles = [];
  let shared = false;
  info.shares = [];
  if (scene === 4) {
    info.peers = [];
    Object.assign(links()[0], {
      target_env: "app",
      delivery_mode: "file",
      relay_peer: null,
    });
    Object.assign(details[ids[0]], {
      root: trace.offline.repo,
      patch: trace.offline.patch,
      count: 1,
      diff: trace.offline.diff,
      files: [{ ...details[ids[0]].files.at(-1), path: "retry-policy.ini" }],
    });
  }

  const rows = split ? [] : ids.slice(0, 8);
  const peer = info.peers[0]?.[0];
  info.listener = null;
  info.jobs = [];
  info.selected = [];
  info.count = 0;
  if (scene === 1) info.peers.splice(0);
  const clip = (text) => localStorage.setItem("demo-clipboard", text);
  const refresh = () => emit("network-update", { refresh: true });
  const channel = new BroadcastChannel("vdi-demo");
  function save(d) {
    details[d.id] = d;
    if (!rows.includes(d.id)) rows.unshift(d.id);
    history.unshift([d.id, d.status]);
    return d.id;
  }
  function patch(id, body, imported) {
    const diff = new TextDecoder().decode(
      Uint8Array.from(atob(body), (c) => c.charCodeAt(0)),
    );
    return {
      ...details[ids[0]],
      id,
      project: contact.project,
      range: "since_sync",
      status: imported ? "received" : "exported",
      scope: "full",
      sender: info.device,
      recipient: imported ? info.device : contact.device,
      root: imported ? root : null,
      terminal: {
        base: imported ? reverse.base_tree : cfg.base_tree,
        target: imported ? reverse.target_tree : cfg.target_tree,
        peer: contact.device,
        imported,
      },
      files: [{ ...details[ids[0]].files.at(-1), path: "retry-policy.ini" }],
      count: 1,
      diff,
    };
  }
  function progress(j) {
    j.status = "active";
    refresh();
    let done = 0;
    const timer = setInterval(() => {
      done += 8;
      emit("network-update", { id: j.id, done: done << 20, total: 64 << 20 });
      if (done === 64) {
        clearInterval(timer);
        setTimeout(() => {
          j.status = "complete";
          if (j.direction === "in") receivedFiles.push(...j.names);
          refresh();
        }, 700);
      }
    }, 250);
  }
  channel.onmessage = ({ data }) => {
    if (data.shared) shared = true;
    if (data.packet) {
      save({ ...data.packet, status: "received" });
      refresh();
    }
    if (data.offer) {
      info.jobs.unshift({
        ...data.offer,
        direction: "in",
        peer,
        status: "pending",
      });
      refresh();
    }
    if (data.accept) progress(info.jobs.find((j) => j.id === data.accept));
  };
  return {
    operation(r) {
      const d = details[r.id];
      switch (r.op) {
        case "contact_copy":
          clip(
            r.powershell
              ? trace.link.script
              : "VDIBRIDGE-LINK/1 " +
                  JSON.stringify({
                    ...contact,
                    device: info.device,
                    hash: details[ids[0]].base,
                  }),
          );
          return true;
        case "contact_read":
          return {
            contact: read(r.text),
            folder: { root, hash: details[ids[0]].base, tree: contact.tree },
          };
        case "connect":
          connected = {
            target_env: r.target_env,
            delivery_mode: r.delivery_mode,
            relay_peer: r.relay_peer,
          };
          return true;
        case "overview":
          if ([4, 6].includes(scene)) return links();
          return connected
            ? links()
                .slice(0, 1)
                .map((l) => ({
                  ...l,
                  ...connected,
                  project: contact.project,
                  terminal: true,
                  peer: contact.device,
                }))
            : [];
        case "list":
          return r.offset
            ? []
            : r.history
              ? history
              : rows.map((id) => [id, details[id].status]);
        case "export":
          return save(patch(ack.package_id, cfg.patch, false));
        case "terminal_command":
          clip(trace.apply.script);
          if (!windows) d.status = "waiting";
          return true;
        case "terminal_status":
          clip(trace.drift.script);
          return true;
        case "terminal_export":
          clip(trace.reverse.script);
          return true;
        case "read_clipboard":
          if (scene === 4) return trace.offline.code;
          return localStorage.getItem("demo-clipboard");
        case "manual_ack":
          if (r.text !== trace.apply.output)
            throw Error("완료 코드가 일치하지 않습니다.");
          if (r.approve) save({ ...details[ack.package_id], status: "synced" });
          return ack.package_id;
        case "receive":
          if (scene === 4 && r.text === trace.offline.code) {
            return save({
              ...details[ids[0]],
              id: crypto.randomUUID(),
              status: "received",
              ack: null,
            });
          }
          if (r.text !== trace.reverse.output)
            throw Error("VDI 출력이 다릅니다.");
          return save(patch(crypto.randomUUID(), reverse.patch, true));
        case "git":
          if (d?.terminal?.imported && r.action === "review")
            return { text: d.diff, pages: 1 };
          break;
        case "command":
          if (scene === 4) {
            const command = trace.offline.commands[r.shell][r.action];
            if (r.copy) clip(command);
            return command;
          }
          break;
        case "apply":
        case "verify":
          d.status = "applied";
          return d.id;
      }
    },
    network(r) {
      switch (r.op) {
        case "copy_pair":
          if (!info.listener) throw Error("수신을 먼저 시작하세요.");
          clip(
            `VDIBRIDGE-PAIR/1 address=${info.listener} device=${info.device} fingerprint=${info.fingerprint}`,
          );
          return true;
        case "packet": {
          const d = details[r.id];
          d.status = "waiting";
          channel.postMessage({ packet: d });
          return true;
        }
        case "inbox":
          return receivedFiles;
        case "share":
          info.shares = [["docs", "/Users/dev/Shared/project-docs"]];
          channel.postMessage({ shared: true });
          return true;
        case "browse":
          return !shared
            ? []
            : r.share
              ? [["guide.pdf", false]]
              : [["docs", "project-docs"]];
        case "download":
          receivedFiles.push(r.path);
          return true;
        case "pick":
          info.selected.push(r.folder ? "screens" : "release-notes.pdf");
          info.count = info.selected.length;
          return true;
        case "send": {
          const j = job(
            crypto.randomUUID(),
            peer,
            "out",
            "queued",
            info.selected[0],
            info.count,
          );
          j.names = info.selected.flatMap((n) =>
            n === "screens" ? ["screens/home.png"] : [n],
          );
          info.jobs.unshift(j);
          if (split) channel.postMessage({ offer: j });
          else progress(j);
          return true;
        }
        case "decide": {
          const j = info.jobs.find((j) => j.id === r.id);
          if (r.accept) {
            channel.postMessage({ accept: j.id });
            progress(j);
          } else j.status = "rejected";
          return true;
        }
      }
    },
  };
}
