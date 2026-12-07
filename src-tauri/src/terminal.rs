use crate::{
    git_engine as g,
    models::*,
    package::{self, sha256, Packet},
    state::Store,
    sync::now,
};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

const LINK: &str = "VDIBRIDGE-LINK/1 ";
pub const ACK: &str = "VDIBRIDGE-ACK/1 ";
pub const PATCH: &str = "VDIBRIDGE-VDI-PATCH/1 ";
const COMMAND_LIMIT: usize = 120 * 1024;
fn parse<T: DeserializeOwned>(text: &str, prefix: &str, limit: usize) -> Result<T> {
    ensure!(text.len() <= limit, "텍스트가 크기 상한을 넘습니다.");
    Ok(serde_json::from_str(
        text.trim()
            .strip_prefix(prefix)
            .context("텍스트의 시작 표시를 확인하세요.")?,
    )?)
}
fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contact {
    pub project: String,
    pub device: String,
    pub hash: Option<String>,
    pub tree: String,
    pub omit: Vec<String>,
}
pub fn contact(text: &str) -> Result<Contact> {
    let c: Contact = parse(text, LINK, COMMAND_LIMIT)?;
    ensure!(
        !c.project.trim().is_empty()
            && c.project.len() <= 256
            && package::digest(&c.device)
            && oid(&c.tree)
            && c.hash.as_ref().is_none_or(|v| package::digest(v)),
        "연결 정보의 프로젝트, 기기 ID 또는 해시를 확인하세요."
    );
    Selection {
        exclude: c.omit.clone(),
        ..Default::default()
    }
    .check()?;
    Ok(c)
}
fn script(cfg: Value, body: &str) -> Result<String> {
    let s = format!(
        "& {{\n{}{}\n}}",
        include_str!("terminal/hash.ps1"),
        include_str!("terminal/common.ps1")
            .replace("__CONFIG__", &STANDARD.encode(serde_json::to_vec(&cfg)?))
            .replace("__BODY__", body)
    );
    ensure!(s.len()<COMMAND_LIMIT,"명령이 120 KiB 이상입니다. 변경을 여러 커밋 범위로 나누거나 승인된 패치 파일 전달 경로를 사용하세요.");
    Ok(s)
}
pub fn connection(
    store: &Store,
    path: &Path,
    omit: &[String],
    project: &str,
    ps: bool,
) -> Result<String> {
    let (root, hash) = store.candidate(path, omit)?;
    let project = if project.trim().is_empty() {
        root.file_name()
            .and_then(|n| n.to_str())
            .context("프로젝트 이름을 입력하세요.")?
    } else {
        project
    };
    if ps {
        return script(
            json!({"connect":true,"base_tree_oid":g::snapshot_tree(&store.1,&root,&g::load_snapshot(&store.1,&hash)?)?,"project":project,"device":sha256(uuid::Uuid::new_v4().as_bytes())?,"omit":omit}),
            include_str!("terminal/link.ps1"),
        );
    }
    Ok(format!(
        "{LINK}{}",
        serde_json::to_string(&Contact {
            project: project.into(),
            device: store.device()?,
            hash: Some(hash),
            tree: g::head_tree(&root, "HEAD", omit)?,
            omit: omit.to_vec()
        })?
    ))
}
pub fn patch_command(p: &Packet, action: &str, message: &str) -> Result<String> {
    let t =
        p.m.terminal
            .as_ref()
            .filter(|t| !t.imported && t.peer == p.m.recipient && oid(&t.base) && oid(&t.target))
            .context("VDI 터미널 연결에서 만든 패치를 선택하세요.")?;
    ensure!(p.m.kind == Kind::Patch, "패치를 선택하세요.");
    let mut cfg = json!({"peer":t.peer,"id":p.m.id,"manifest":p.manifest_hash,
        "sha256":p.m.payload_sha256,"base_tree":t.base,"target_tree":t.target,"omit":p.m.selection.exclude});
    let body = match action {
        "apply" => {
            ensure!(p.body.len() < COMMAND_LIMIT, "패치가 120 KiB 이상입니다. 커밋 범위를 나누거나 승인된 파일 전달 경로를 사용하세요.");
            cfg["patch"] = json!(STANDARD.encode(&p.body));
            include_str!("terminal/apply.ps1")
        }
        "review" => "Invoke-BridgeGit diff --cached --stat\nInvoke-BridgeGit diff --no-ext-diff --no-textconv --cached",
        "commit" => {
            ensure!(!message.trim().is_empty() && message.len() <= 4096, "커밋 메시지를 입력하세요.");
            cfg["message"] = json!(message);
            cfg["paths"] = json!(p.m.files.iter().map(|f| &f.path).collect::<Vec<_>>());
            include_str!("terminal/commit.ps1")
        }
        _ => anyhow::bail!("지원하지 않는 명령입니다."),
    };
    script(cfg, body)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManualAck {
    package_id: String,
    manifest_sha256: String,
    target_tree: String,
}
pub fn ack(store: &Store, text: &str, approve: bool) -> Result<String> {
    store.work()?;
    let a: ManualAck = parse(text, ACK, 4096)?;
    let p = store.packet(&a.package_id)?;
    let t =
        p.m.terminal
            .as_ref()
            .context("앱끼리 연결한 프로젝트는 상대 앱이 만든 완료 코드가 필요합니다.")?;
    ensure!(
        p.m.kind == Kind::Patch
            && !t.imported
            && p.m.sender == store.device()?
            && t.peer == p.m.recipient
            && p.manifest_hash == a.manifest_sha256
            && a.target_tree == t.target,
        "완료 코드가 보낸 패키지와 맞지 않습니다."
    );
    let l = store.link(&p.m.project, &p.m.recipient)?;
    ensure!(
        l.terminal && (l.epoch == p.m.epoch || store.status(&p.m.id)? == "synced"),
        "이미 공통 기준이 바뀌었습니다."
    );
    if approve {
        store.confirm_delivery(&p)?;
    }
    Ok(p.m.id)
}
pub fn status_command(store: &Store, project: &str, peer: &str) -> Result<String> {
    store.work()?;
    let l = store.link(project, peer)?;
    script(
        json!({"connect":false,"base_tree_oid":l.tree.context("VDI 터미널 연결을 선택하세요.")?,"omit":l.omitted}),
        include_str!("terminal/link.ps1"),
    )
}
pub fn export_command(
    store: &Store,
    project: &str,
    peer: &str,
    range: Range,
    from: &str,
    to: &str,
) -> Result<String> {
    store.work()?;
    let l = store.link(project, peer)?;
    ensure!(l.terminal, "VDI 터미널 연결을 선택하세요.");
    let tree = l.tree.context("공통 기준 트리가 없습니다.")?;
    script(
        json!({"project":project,"peer":peer,"recipient":store.device()?,"epoch":l.epoch,"base_tree_oid":tree,"range":range,"from":from,"to":to,"omit":l.omitted}),
        include_str!("terminal/export.ps1"),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReturnPatch {
    project: String,
    peer: String,
    recipient: String,
    epoch: i64,
    anchor: String,
    base_tree: String,
    target_tree: String,
    sha256: String,
    patch: String,
    range: Range,
}
pub fn receive(store: &Store, text: &str) -> Result<String> {
    store.work()?;
    let v: ReturnPatch = parse(text, PATCH, package::MAX_PACKAGE_BYTES as usize * 2)?;
    let l = store.link(&v.project, &v.peer)?;
    ensure!(
        l.terminal && v.recipient == store.device()? && v.epoch == l.epoch,
        "이 VDI 연결의 현재 기준에서 다시 내보내세요."
    );
    let bytes = STANDARD.decode(v.patch)?;
    ensure!(
        !bytes.is_empty()
            && bytes.len() <= package::MAX_PACKAGE_BYTES as usize
            && sha256(&bytes)? == v.sha256,
        "패치 크기 또는 SHA-256이 다릅니다."
    );
    let _lock = g::lock(&l.root)?;
    let common = g::load_snapshot(&store.1, &l.baseline)?;
    ensure!(
        g::snapshot_tree(&store.1, &l.root, &common)? == v.anchor,
        "공통 기준 트리가 다릅니다."
    );
    let selection = Selection {
        exclude: l.omitted.clone(),
        ..Default::default()
    };
    let base = if v.base_tree == v.anchor {
        common
    } else {
        let current = g::staged(&store.1, &l.root, &selection)?;
        ensure!(
            g::snapshot_tree(&store.1, &l.root, &current)? == v.base_tree,
            "패치 시작 트리와 Mac 스테이징 트리가 다릅니다."
        );
        current
    };
    let (target, tree) = g::inspect_patch(&store.1, &l.root, &base, &bytes, &selection)?;
    ensure!(tree == v.target_tree, "역방향 패치 목표 트리가 다릅니다.");
    let bytes = g::patch(&store.1, &l.root, &base, &target)?;
    let m = Manifest {
        version: 1,
        terminal: Some(Trees {
            base: v.base_tree,
            target: tree,
            peer: l.peer,
            imported: true,
        }),
        project: l.project,
        sender: v.recipient.clone(),
        recipient: v.recipient,
        id: uuid::Uuid::new_v4().to_string(),
        created: now(),
        kind: Kind::Patch,
        scope: selection.scope().into(),
        selection,
        anchor: l.baseline,
        epoch: l.epoch,
        base: g::save_snapshot(&store.1, &base)?,
        target: g::save_snapshot(&store.1, &target)?,
        files: g::changes(&base, &target),
        bytes: bytes.len() as u64,
        payload_sha256: sha256(&bytes)?,
        receipt: None,
        range: v.range,
    };
    store.receive(&store.encode(&m, &bytes)?)
}
