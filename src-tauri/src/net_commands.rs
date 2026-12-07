use crate::{
    retention,
    transport::{
        discovery,
        files::{self, Policy},
        network::Network,
    },
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{Read, Seek},
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Info,
    CopyPair,
    ParsePair {
        text: String,
    },
    Overview {
        page: usize,
    },
    Start {
        address: String,
    },
    Stop,
    Preset {
        name: String,
    },
    Probe {
        address: String,
    },
    Pair {
        address: String,
        device: String,
        fingerprint: String,
    },
    Unpair {
        peer: String,
    },
    Ping {
        peer: String,
    },
    Tailscale,
    Packet {
        peer: String,
        id: String,
    },
    DropMode {
        active: bool,
    },
    ClearSelection,
    Excludes {
        rules: Vec<String>,
    },
    Pick {
        folder: bool,
    },
    Send {
        peer: String,
    },
    Decide {
        id: String,
        accept: bool,
        policy: Policy,
    },
    CancelTransfer {
        id: String,
    },
    RetryTransfer {
        id: String,
    },
    Inspect {
        id: String,
        page: usize,
    },
    Inbox {
        page: usize,
    },
    Reveal,
    Storage,
    DefaultStorage,
    Mode {
        mode: String,
    },
    Share,
    Unshare {
        id: String,
    },
    Browse {
        peer: String,
        share: String,
        path: String,
        page: usize,
    },
    Download {
        peer: String,
        share: String,
        path: String,
        policy: Policy,
    },
    Retention {
        days: u32,
        mib: u32,
    },
    Cleanup,
}
fn tailscale() -> Result<Value> {
    let mut output = tempfile::tempfile()?;
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        candidates.extend(
            [
                "/usr/local/bin/tailscale",
                "/opt/homebrew/bin/tailscale",
                "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            ]
            .map(PathBuf::from),
        );
    }
    if cfg!(windows) {
        if let Some(root) = std::env::var_os("ProgramFiles") {
            candidates.push(PathBuf::from(root).join("Tailscale/tailscale.exe"));
        }
    }
    let mut cmd = Command::new(
        candidates
            .into_iter()
            .find(|p| p.is_file())
            .unwrap_or_else(|| "tailscale".into()),
    );
    cmd.args(["status", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(output.try_clone()?);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!("미설치")),
        Err(e) => return Err(e.into()),
    };
    let start = Instant::now();
    loop {
        if let Some(exit) = child.try_wait()? {
            if !exit.success() {
                return Ok(json!("설치됨 · 상태 조회 불가"));
            }
            break;
        }
        if start.elapsed() > Duration::from_secs(3) || output.metadata()?.len() > 4 << 20 {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(json!("상태 조회 제한 시간 또는 출력 한도 초과"));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    output.rewind()?;
    ensure!(
        output.metadata()?.len() <= 4 << 20,
        "상태 응답이 너무 큽니다."
    );
    let mut buf = Vec::new();
    output.take((4 << 20) + 1).read_to_end(&mut buf)?;
    Ok(serde_json::from_slice(&buf)?)
}
fn tailscale_summary(v: Value) -> Result<Value> {
    if v.is_string() {
        return Ok(v);
    }
    Ok(json!(format!(
        "{} / {}",
        v["BackendState"].as_str().unwrap_or("상태 미상"),
        v["TailscaleIPs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    )))
}
fn launch(net: &Network, id: String) -> Value {
    let n = net.clone();
    let task = id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = n.retry(&task) {
            n.notice_error(&task, &e.to_string());
        }
    });
    json!(id)
}
fn dispatch(app: &AppHandle, req: Request) -> Result<Value> {
    let net = app.state::<Network>();
    let store = &net.store;
    match req {
        Request::ParsePair { text } => Ok(json!(discovery::Invite::parse(&text)?)),
        Request::CopyPair => {
            use tauri_plugin_clipboard_manager::ClipboardExt;
            let text = discovery::invite(net.listening().as_deref(), &store.device()?)?
                .context("수신을 먼저 시작하세요.")?;
            app.clipboard().write_text(text)?;
            Ok(Value::Null)
        }
        Request::Info => {
            let ips = if_addrs::get_if_addrs().unwrap_or_default();
            let status = tailscale().unwrap_or_default();
            Ok(json!(discovery::discover(
                ips.iter().map(|i| i.ip()),
                &status,
                discovery::invite(net.listening().as_deref(), &store.device()?)?
            )))
        }
        Request::Overview { page } => {
            let db = store.db()?;
            let peers = db
                .prepare("SELECT id,address FROM peers ORDER BY address")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let jobs=db.prepare("SELECT id,peer,direction,status,detail,json_extract(manifest,'$[0].path'),json_array_length(manifest),(SELECT count(*) FROM skipped_files s WHERE s.id=transfers.id) FROM transfers ORDER BY updated DESC,rowid DESC LIMIT 50 OFFSET ?")?.query_map([page.saturating_mul(50)],|r|Ok(json!({"id":r.get::<_,String>(0)?,"peer":r.get::<_,String>(1)?,"direction":r.get::<_,String>(2)?,"status":r.get::<_,String>(3)?,"detail":r.get::<_,String>(4)?,"first":r.get::<_,Option<String>>(5)?,"count":r.get::<_,usize>(6)?,"skipped":r.get::<_,usize>(7)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let (days, bytes): (u32, u64) =
                db.query_row("SELECT days,bytes FROM retention", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            let mode: String =
                db.query_row("SELECT value FROM preferences WHERE name='mode'", [], |r| {
                    r.get(0)
                })?;
            let root: String = db.query_row(
                "SELECT COALESCE((SELECT value FROM preferences WHERE name='storage'),?)",
                [store.1.to_str()],
                |r| r.get(0),
            )?;
            let preset: String = db.query_row(
                "SELECT COALESCE((SELECT value FROM preferences WHERE name='preset'),'')",
                [],
                |r| r.get(0),
            )?;
            drop(db);
            let selected = net.selection.lock().unwrap();
            Ok(
                json!({"preset":preset,"device":store.device()?,"fingerprint":crate::transport::tls::fingerprint(&store.device()?)?,"listener":net.listening(),"vault":store.4,"peers":peers,"jobs":jobs,"shares":net.shares(true)?,"selected":selected.iter().filter_map(|p|p.file_name().map(|n|n.to_string_lossy())).take(50).collect::<Vec<_>>(),"count":selected.len(),"inbox":PathBuf::from(root).join("inbox"),"mode":mode,"excludes":net.excludes()?,"days":days,"mib":bytes>>20}),
            )
        }
        Request::Preset { name } => {
            let (role, mode) = match name.as_str() {
                "mac" => ("work", "clipboard"),
                "host" => ("relay", "private"),
                "apps" => ("work", "clipboard"),
                _ => anyhow::bail!("환경을 선택하세요."),
            };
            {
                let mut db = store.db()?;
                let tx = db.transaction()?;
                tx.execute("UPDATE settings SET role=?", [role])?;
                tx.execute(
                    "INSERT OR REPLACE INTO preferences VALUES('preset',?),('mode',?)",
                    [&name, mode],
                )?;
                tx.commit()?;
            }
            if name == "host" && net.listening().is_none() {
                let start = || -> Result<String> {
                    let sock = std::net::UdpSocket::bind("0.0.0.0:0")?;
                    sock.connect("192.0.2.1:9")?;
                    net.start(&format!("{}:47321", sock.local_addr()?.ip()))
                };
                if let Err(e) = start() {
                    return Ok(json!(format!(
                        "전달 역할을 저장했습니다. 수신할 사설 IP와 포트를 직접 선택하세요. {e}"
                    )));
                }
            }
            if name == "host" {
                store.db()?.execute(
                    "INSERT OR REPLACE INTO preferences VALUES('host_listener',?)",
                    [net.listening()],
                )?;
            } else {
                store
                    .db()?
                    .execute("DELETE FROM preferences WHERE name='host_listener'", [])?;
            }
            Ok(json!("환경을 저장했습니다."))
        }
        Request::Start { address } => {
            let addr = net.start(&address)?;
            store.db()?.execute("INSERT OR REPLACE INTO preferences SELECT 'host_listener',? WHERE EXISTS(SELECT 1 FROM settings WHERE role='relay')",[&addr])?;
            Ok(json!(addr))
        }
        Request::Stop => {
            store
                .db()?
                .execute("DELETE FROM preferences WHERE name='host_listener'", [])?;
            net.stop();
            Ok(Value::Null)
        }
        Request::Probe { address } => {
            let device = Network::probe(&address)?;
            Ok(json!({"device":device,"fingerprint":crate::transport::tls::fingerprint(&device)?}))
        }
        Request::Pair {
            address,
            device,
            fingerprint,
        } => {
            net.pair(&address, &device, &fingerprint)?;
            Ok(Value::Null)
        }
        Request::Unpair { peer } => {
            net.unpair(&peer)?;
            Ok(Value::Null)
        }
        Request::Ping { peer } => {
            net.ping(&peer)?;
            Ok(Value::Null)
        }
        Request::Tailscale => tailscale_summary(tailscale()?),
        Request::Packet { peer, id } => {
            net.packet(&peer, &id).context(
                "사설망 전송에 실패했습니다. 클립보드나 패키지 파일로 전달할 수 있습니다.",
            )?;
            Ok(Value::Null)
        }
        Request::DropMode { active } => {
            net.drop_files.store(active, Ordering::Release);
            Ok(Value::Null)
        }
        Request::Excludes { rules } => {
            net.set_excludes(rules)?;
            Ok(Value::Null)
        }
        Request::ClearSelection => {
            net.selection.lock().unwrap().clear();
            Ok(Value::Null)
        }
        Request::Pick { folder } => {
            let dlg = app.dialog().file();
            let paths = if folder {
                dlg.blocking_pick_folder().map(|p| vec![p])
            } else {
                dlg.blocking_pick_files()
            };
            if let Some(paths) = paths {
                let mut paths = paths
                    .into_iter()
                    .map(|p| p.into_path())
                    .collect::<Result<Vec<PathBuf>, _>>()?;
                let mut selected = net.selection.lock().unwrap();
                let previous = selected.len();
                selected.append(&mut paths);
                if let Err(e) = files::selected(&selected, &store.1) {
                    selected.truncate(previous);
                    return Err(e);
                }
            }
            Ok(Value::Null)
        }
        Request::Send { peer } => {
            let mut selection = net.selection.lock().unwrap();
            let id = net.queue(&peer, &selection)?;
            selection.clear();
            Ok(launch(&net, id))
        }
        Request::Decide { id, accept, policy } => {
            net.decide(&id, accept, policy)?;
            Ok(Value::Null)
        }
        Request::CancelTransfer { id } => {
            net.cancel(&id)?;
            Ok(Value::Null)
        }
        Request::RetryTransfer { id } => Ok(launch(&net, id)),
        Request::Inspect { id, page } => {
            let db = store.db()?;
            let mut q=db.prepare("SELECT json_extract(e.value,'$.path'),json_extract(e.value,'$.size') FROM transfers,json_each(manifest) e WHERE transfers.id=? LIMIT 50 OFFSET ?")?;
            let rows = q
                .query_map(rusqlite::params![id, page.saturating_mul(50)], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(json!(rows))
        }
        Request::Inbox { page } => Ok(json!(files::inbox_page(
            &store.storage_root(None)?.join("inbox"),
            page
        )?)),
        Request::DefaultStorage => {
            store
                .db()?
                .execute("DELETE FROM preferences WHERE name='storage'", [])?;
            Ok(Value::Null)
        }
        Request::Storage => {
            if let Some(p) = app.dialog().file().blocking_pick_folder() {
                store.choose_storage(&p.into_path()?)?;
            }
            Ok(Value::Null)
        }
        Request::Mode { mode } => {
            ensure!(
                matches!(mode.as_str(), "private" | "clipboard" | "file"),
                "전달 방식을 선택하세요."
            );
            store
                .db()?
                .execute("UPDATE preferences SET value=? WHERE name='mode'", [mode])?;
            Ok(Value::Null)
        }
        Request::Reveal => {
            let dir = store.storage_root(None)?.join("inbox");
            files::root(&dir)?;
            let program = if cfg!(target_os = "macos") {
                "open"
            } else if cfg!(windows) {
                "explorer.exe"
            } else {
                "xdg-open"
            };
            Command::new(program).arg(dir).spawn()?;
            Ok(Value::Null)
        }
        Request::Share => {
            if let Some(p) = app.dialog().file().blocking_pick_folder() {
                net.add_share(&p.into_path()?)?;
            }
            Ok(Value::Null)
        }
        Request::Unshare { id } => {
            store.db()?.execute("DELETE FROM shares WHERE id=?", [id])?;
            Ok(Value::Null)
        }
        Request::Browse {
            peer,
            share,
            path,
            page,
        } => net.remote(&peer, &share, &path, page),
        Request::Download {
            peer,
            share,
            path,
            policy,
        } => Ok(launch(
            &net,
            net.queue_download(&peer, &share, &path, policy)?,
        )),
        Request::Retention { days, mib } => {
            retention::settings(store, days, u64::from(mib) << 20)?;
            Ok(Value::Null)
        }
        Request::Cleanup => retention::cleanup(store),
    }
}
#[tauri::command]
pub async fn network(app: AppHandle, request: Request) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        dispatch(&app, request).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}
