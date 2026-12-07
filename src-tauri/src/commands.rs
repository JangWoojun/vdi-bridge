use crate::{
    git_engine as g,
    models::{DeliveryMode, InitialSettings, ProjectSettings, Role, TargetEnv},
    package,
    shell_cmd::{Action, Shell},
    state::Store,
    sync::Export,
    transport,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
#[derive(Default)]
pub struct Session {
    active: Mutex<Option<Arc<AtomicBool>>>,
    folder: Mutex<Option<(PathBuf, Vec<String>)>>,
}
#[derive(Serialize)]
pub struct Diagnostics {
    os: &'static str,
    arch: &'static str,
    role: Role,
    git: Result<String, String>,
    device: String,
}
#[tauri::command]
pub async fn diagnostics(app: AppHandle) -> Result<Diagnostics, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.state::<Store>();
        Ok(Diagnostics {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            role: s.role()?,
            git: g::version(),
            device: s.device().map_err(|e| e.to_string())?,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn set_role(store: State<'_, Store>, role: Role) -> Result<Role, String> {
    store.set_role(role)
}
#[tauri::command]
pub fn cancel(session: State<'_, Session>) {
    if let Ok(active) = session.active.lock() {
        if let Some(f) = active.as_ref() {
            f.store(true, Ordering::Relaxed)
        }
    }
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Overview,
    ContactCopy {
        project: String,
        powershell: bool,
    },
    ContactRead {
        text: String,
    },
    TerminalCommand {
        id: String,
        action: String,
        message: String,
    },
    TerminalStatus {
        project: String,
        peer: String,
    },
    TerminalExport {
        project: String,
        peer: String,
        range: crate::models::Range,
        from: String,
        to: String,
    },
    ManualAck {
        text: String,
        approve: bool,
    },
    Folder {
        omit: Vec<String>,
    },
    ProjectSettings {
        project: String,
        peer: String,
        target_env: TargetEnv,
        delivery_mode: DeliveryMode,
        relay_peer: Option<String>,
    },
    Connect {
        target_env: Option<TargetEnv>,
        delivery_mode: Option<DeliveryMode>,
        relay_peer: Option<String>,
        project: String,
        peer: String,
        authority: String,
        expected: String,
    },
    Paths {
        project: String,
        peer: String,
        offset: usize,
    },
    Export {
        spec: Export,
    },
    List {
        history: bool,
        offset: usize,
    },
    Detail {
        id: String,
        page: usize,
    },
    Open,
    Save {
        id: String,
    },
    ReadClipboard,
    Receive {
        text: String,
    },
    Copy {
        id: String,
        split: bool,
        index: usize,
    },
    Check {
        id: String,
        three: bool,
    },
    Apply {
        id: String,
        three: bool,
    },
    Verify {
        id: String,
    },
    Accept {
        id: String,
    },
    Command {
        id: String,
        shell: Shell,
        action: Action,
        message: String,
        copy: bool,
    },
    Git {
        id: String,
        action: String,
        message: String,
        page: usize,
    },
}
pub fn import_file(store: &Store, p: &Path) -> Result<String> {
    ensure!(
        p.extension()
            .and_then(|v| v.to_str())
            .is_some_and(|v| v.eq_ignore_ascii_case("vdibridge")),
        ".vdibridge 파일을 선택하세요."
    );
    store.receive(&package::bounded_file(p)?)
}
pub fn export_file(store: &Store, id: &str, p: &Path) -> Result<()> {
    let parent = dunce::canonicalize(p.parent().context("저장 경로가 없습니다.")?)?;
    ensure!(
        p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("vdibridge"))
            && !parent.starts_with(&store.1),
        "앱 데이터 폴더 바깥에 .vdibridge 파일로 저장하세요."
    );
    let raw = store.raw(id)?;
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(&raw)?;
    f.as_file().sync_all()?;
    f.persist(p)?;
    store.delivered(id)
}
pub fn dropped(app: AppHandle, paths: Vec<PathBuf>) {
    tauri::async_runtime::spawn_blocking(move || {
        let net = app.state::<crate::transport::network::Network>();
        if net.drop_files.load(Ordering::Acquire) {
            if crate::transport::files::selected(&paths, &net.store.1).is_ok() {
                *net.selection.lock().unwrap() = paths;
                net.changed();
            } else {
                let _ = app.emit_to(
                    "main",
                    "network-update",
                    serde_json::json!({"error":"공유할 수 있는 일반 파일이나 폴더를 선택하세요."}),
                );
            }
            return;
        }
        for p in paths {
            let result = crate::retention::guard(&net.store, "maintenance.lock", false)
                .and_then(|_g| import_file(&app.state::<Store>(), &p))
                .map_err(|e| format!("{e:#}"));
            let _ = app.emit_to("main", "package-drop", result);
        }
    });
}
fn page_text(b: &[u8], page: usize) -> String {
    let boundary = |mut n: usize| {
        n = n.min(b.len());
        while n < b.len() && b[n] & 0xc0 == 0x80 {
            n += 1;
        }
        n
    };
    let start = page.saturating_mul(8192);
    String::from_utf8_lossy(&b[boundary(start)..boundary(start.saturating_add(8192))]).into_owned()
}
fn dispatch(app: &AppHandle, req: Request) -> Result<Value> {
    let store = app.state::<Store>();
    let session = app.state::<Session>();
    match req {
        Request::Overview => {
            store.recover()?;
            Ok(json!(store.links()?))
        }
        Request::ContactCopy {
            project,
            powershell,
        } => {
            let (path, omit) = session
                .folder
                .lock()
                .unwrap()
                .clone()
                .context("먼저 저장소를 선택하세요.")?;
            let text = crate::terminal::connection(&store, &path, &omit, &project, powershell)?;
            app.clipboard().write_text(text)?;
            Ok(Value::Null)
        }
        Request::ContactRead { text } => {
            let c = crate::terminal::contact(&text)?;
            let (root, _) = session
                .folder
                .lock()
                .unwrap()
                .clone()
                .context("먼저 저장소를 선택하세요.")?;
            let (_, hash) = store.candidate(&root, &c.omit)?;
            let tree = g::head_tree(&root, "HEAD", &c.omit)?;
            *session.folder.lock().unwrap() = Some((root.clone(), c.omit.clone()));
            Ok(json!({"contact":c,"folder":{"root":root,"hash":hash,"tree":tree}}))
        }
        Request::TerminalCommand {
            id,
            action,
            message,
        } => {
            let p = store.packet(&id)?;
            app.clipboard()
                .write_text(crate::terminal::patch_command(&p, &action, &message)?)?;
            if action == "apply" {
                store.delivered(&id)?;
            }
            Ok(Value::Null)
        }
        Request::TerminalStatus { project, peer } => {
            app.clipboard()
                .write_text(crate::terminal::status_command(&store, &project, &peer)?)?;
            Ok(Value::Null)
        }
        Request::TerminalExport {
            project,
            peer,
            range,
            from,
            to,
        } => {
            app.clipboard().write_text(crate::terminal::export_command(
                &store, &project, &peer, range, &from, &to,
            )?)?;
            Ok(Value::Null)
        }
        Request::ManualAck { text, approve } => {
            Ok(json!(crate::terminal::ack(&store, &text, approve)?))
        }
        Request::Folder { omit } => {
            let f = app
                .dialog()
                .file()
                .blocking_pick_folder()
                .context("폴더 선택을 취소했습니다.")?
                .into_path()?;
            let (root, hash) = store.candidate(&f, &omit)?;
            let tree = g::head_tree(&root, "HEAD", &omit).ok();
            *session.folder.lock().unwrap() = Some((root.clone(), omit));
            Ok(json!({"root":root,"hash":hash,"tree":tree}))
        }
        Request::ProjectSettings {
            project,
            peer,
            target_env,
            delivery_mode,
            relay_peer,
        } => {
            store.project_settings(
                &project,
                &peer,
                &ProjectSettings {
                    target_env,
                    delivery_mode,
                    relay_peer,
                },
            )?;
            Ok(Value::Null)
        }
        Request::Connect {
            target_env,
            delivery_mode,
            relay_peer,
            project,
            peer,
            authority,
            expected,
        } => {
            let (path, omit) = session
                .folder
                .lock()
                .unwrap()
                .clone()
                .context("먼저 저장소 폴더를 선택하세요.")?;
            store.connect_project(
                &path,
                (&project, &peer),
                &authority,
                &expected,
                &omit,
                InitialSettings {
                    target_env,
                    delivery_mode,
                    relay_peer,
                },
            )?;
            Ok(Value::Null)
        }
        Request::Paths {
            project,
            peer,
            offset,
        } => {
            store.work()?;
            let l = store.link(&project, &peer)?;
            let raw = g::git(
                &l.root,
                &[
                    "ls-files",
                    "-z",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                ],
            )?;
            let paths = std::str::from_utf8(&raw)?
                .split('\0')
                .filter(|p| !p.is_empty() && !package::excluded(p))
                .skip(offset)
                .take(50)
                .collect::<Vec<_>>();
            Ok(json!(paths))
        }
        Request::Export { spec } => Ok(json!(store.export(&spec)?)),
        Request::List { history, offset } => Ok(json!(store.list(history, offset)?)),
        Request::Detail { id, page } => {
            let p = store.packet(&id)?;
            let l = if store.role().map_err(anyhow::Error::msg)? == Role::Work {
                store.incoming(&p).ok()
            } else {
                None
            };
            let branch = l.as_ref().and_then(|l| g::branch(&l.root).ok());
            let path = store.patch_path(&id)?;
            Ok(json!({
                "id":id, "kind":p.m.kind, "project":p.m.project, "sender":p.m.sender,
                "recipient":p.m.recipient, "scope":p.m.scope, "range":p.m.range,
                "base":p.m.base, "target":p.m.target, "created":p.m.created,
                "payload_sha256":p.m.payload_sha256, "bytes":p.m.bytes,"wire_bytes":p.wire_bytes,"max_bytes":package::MAX_PACKAGE_BYTES,
                "status":store.status(&id)?,"terminal":p.m.terminal,
                "files":p.m.files.iter().skip(page.saturating_mul(50)).take(50).collect::<Vec<_>>(),
                "count":p.m.files.len(),
                "diff":if p.m.kind==crate::models::Kind::Patch{page_text(&p.body,page)}else{String::new()},
                "upstream":l.as_ref().and_then(|l|g::upstream(&l.root).ok()).map(|(remote,reference)|format!("{remote} / {reference}")),
                "root":l.map(|l|l.root),"branch":branch,"patch":path.exists().then_some(path),
                "receipt":p.m.receipt,"ack":store.ack(&id)?
            }))
        }
        Request::Open => {
            let p = app
                .dialog()
                .file()
                .add_filter("VDI Bridge", &["vdibridge"])
                .blocking_pick_file()
                .context("파일 선택을 취소했습니다.")?
                .into_path()?;
            Ok(json!(import_file(&store, &p)?))
        }
        Request::Save { id } => {
            let p = app
                .dialog()
                .file()
                .add_filter("VDI Bridge", &["vdibridge"])
                .set_file_name(format!("{id}.vdibridge"))
                .blocking_save_file()
                .context("저장을 취소했습니다.")?
                .into_path()?;
            export_file(&store, &id, &p)?;
            Ok(Value::Null)
        }
        Request::ReadClipboard => {
            let text = app
                .clipboard()
                .read_text()
                .context("클립보드를 읽을 수 없습니다. 입력란에 직접 붙여 넣으세요.")?;
            ensure!(
                text.len() <= package::MAX_PACKAGE_BYTES as usize * 2,
                "전달 코드 {}바이트가 상한 {}바이트를 넘습니다.",
                text.len(),
                package::MAX_PACKAGE_BYTES * 2
            );
            ensure!(
                [crate::terminal::ACK, crate::terminal::PATCH, "VDIBRIDGE/1 "]
                    .iter()
                    .any(|p| text.trim_start().starts_with(p)),
                "클립보드에 VDI Bridge 코드가 없습니다."
            );
            Ok(json!(text))
        }
        Request::Receive { text } if text.trim_start().starts_with(crate::terminal::PATCH) => {
            Ok(json!(crate::terminal::receive(&store, &text)?))
        }
        Request::Receive { text } => Ok(json!(store.receive(&transport::assemble(&text)?)?)),
        Request::Copy { id, split, index } => {
            let (text, count) = transport::envelope(&store.raw(&id)?, split, index)?;
            app.clipboard().write_text(text)?;
            store.copied(&id, index, count)?;
            Ok(json!(count))
        }
        Request::Check { id, three } => {
            store.check(&id, three)?;
            Ok(Value::Null)
        }
        Request::Apply { id, three } => Ok(json!(store.apply(&id, three)?)),
        Request::Verify { id } => Ok(json!(store.verify(&id)?)),
        Request::Accept { id } => {
            store.accept_receipt(&store.packet(&id)?)?;
            Ok(Value::Null)
        }
        Request::Command {
            id,
            shell,
            action,
            message,
            copy,
        } => {
            let s = store.command(&id, shell, action, &message)?;
            if copy {
                app.clipboard().write_text(s.clone())?;
            }
            Ok(json!(s))
        }
        Request::Git {
            id,
            action,
            message,
            page,
        } => {
            let s = store.git_action(&id, &action, &message)?;
            Ok(json!({"text":page_text(s.as_bytes(),page),"pages":s.len().div_ceil(8192)}))
        }
    }
}
#[tauri::command]
pub async fn operation(app: AppHandle, request: Request) -> Result<Value, String> {
    let flag = Arc::new(AtomicBool::new(false));
    {
        let session = app.state::<Session>();
        let mut active = session.active.lock().unwrap();
        if active.is_some() {
            return Err("다른 작업이 진행 중입니다.".into());
        }
        *active = Some(flag.clone());
    }
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        g::job(flag, || {
            crate::retention::guard(&handle.state::<Store>(), "maintenance.lock", false)
                .and_then(|_g| dispatch(&handle, request))
                .map_err(|e| format!("{e:#}"))
        })
    })
    .await;
    *app.state::<Session>().active.lock().unwrap() = None;
    result.map_err(|e| e.to_string())?
}
