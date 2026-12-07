use crate::{
    git_engine as g,
    models::*,
    package::{self, sha256, Packet},
    state::Store,
};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::MutexGuard,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Link {
    pub project: String,
    pub peer: String,
    pub root: PathBuf,
    pub authority: String,
    pub baseline: String,
    pub epoch: i64,
    #[serde(flatten)]
    pub settings: ProjectSettings,
    pub terminal: bool,
    pub tree: Option<String>,
    pub omitted: Vec<String>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub project: String,
    pub peer: String,
    pub range: Range,
    pub selection: Selection,
    pub from: String,
    pub to: String,
    pub kind: Kind,
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn log(db: &Connection, id: &str, status: &str) -> Result<()> {
    db.execute(
        "INSERT INTO history(package,status) VALUES(?,?)",
        [id, status],
    )?;
    Ok(())
}
fn validate_relay(peer: Option<&str>) -> Result<()> {
    ensure!(
        peer.is_none_or(package::digest),
        "전달 기기 ID를 확인하세요."
    );
    Ok(())
}
impl Store {
    pub fn db(&self) -> Result<MutexGuard<'_, Connection>> {
        self.0
            .lock()
            .map_err(|_| anyhow::anyhow!("상태 저장소를 다시 여세요."))
    }
    pub fn work(&self) -> Result<()> {
        ensure!(
            self.role().map_err(anyhow::Error::msg)? == Role::Work,
            "작업 기기 역할로 전환하세요."
        );
        Ok(())
    }
    pub fn links(&self) -> Result<Vec<Link>> {
        let db = self.db()?;
        let mut q = db.prepare(
            "SELECT project,peer,root,authority,baseline,epoch,omitted,EXISTS(SELECT 1 FROM terminal_links t WHERE t.project=links.project AND t.peer=links.peer),(SELECT tree FROM terminal_links t WHERE t.project=links.project AND t.peer=links.peer),profile FROM links JOIN project_profiles USING(project,peer) ORDER BY project,peer",
        )?;
        let rows = q.query_map([], |r| {
            Ok(Link {
                project: r.get(0)?,
                peer: r.get(1)?,
                root: PathBuf::from(r.get::<_, String>(2)?),
                authority: r.get(3)?,
                baseline: r.get(4)?,
                epoch: r.get(5)?,
                settings: serde_json::from_str(&r.get::<_, String>(9)?).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        9,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?,
                terminal: r.get(7)?,
                tree: r.get(8)?,
                omitted: serde_json::from_str(&r.get::<_, String>(6)?).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        6,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn link(&self, project: &str, peer: &str) -> Result<Link> {
        self.links()?
            .into_iter()
            .find(|l| l.project == project && l.peer == peer)
            .context("상대 기기와 프로젝트 기준을 먼저 확인하세요.")
    }
    fn locked(&self, l: Link) -> Result<(std::fs::File, Link)> {
        let lock = g::lock(&l.root)?;
        let current = self.link(&l.project, &l.peer)?;
        Ok((lock, current))
    }
    pub fn candidate(&self, root: &Path, omit: &[String]) -> Result<(PathBuf, String)> {
        self.work()?;
        let root = g::root(root)?;
        ensure!(
            self.storage_roots()?
                .iter()
                .all(|p| !root.starts_with(p) && !p.starts_with(&root)),
            "프로젝트와 앱 데이터 폴더가 겹칩니다."
        );
        let sel = Selection {
            exclude: omit.to_vec(),
            ..Default::default()
        };
        sel.check()?;
        let s = g::at(&self.1, &root, "HEAD", &sel)?;
        Ok((root, g::save_snapshot(&self.1, &s)?))
    }
    pub fn project_settings(
        &self,
        project: &str,
        peer: &str,
        settings: &ProjectSettings,
    ) -> Result<()> {
        validate_relay(settings.relay_peer.as_deref())?;
        ensure!(
            self.db()?.execute(
                "UPDATE project_profiles SET profile=? WHERE project=? AND peer=?",
                params![serde_json::to_string(settings)?, project, peer]
            )? == 1,
            "연결된 프로젝트를 선택하세요."
        );
        Ok(())
    }
    #[cfg(test)]
    pub fn connect(
        &self,
        root: &Path,
        project: &str,
        peer: &str,
        authority: &str,
        expected: &str,
        omit: &[String],
    ) -> Result<()> {
        self.connect_project(
            root,
            (project, peer),
            authority,
            expected,
            omit,
            Default::default(),
        )
    }
    pub fn connect_project(
        &self,
        root: &Path,
        link: (&str, &str),
        authority: &str,
        expected: &str,
        omit: &[String],
        settings: InitialSettings,
    ) -> Result<()> {
        let (project, peer) = link;
        validate_relay(settings.relay_peer.as_deref())?;
        ensure!(
            package::digest(peer)
                && peer != self.device()?
                && !project.trim().is_empty()
                && project.len() <= 256,
            "상대 기기 ID와 프로젝트 이름을 확인하세요."
        );
        let terminal = expected.strip_prefix("tree:");
        let head = if terminal.is_some() {
            Some(g::commit(root, "HEAD")?)
        } else {
            None
        };
        let (root, id) = self.candidate(root, omit)?;
        let valid = if let (Some(tree), Some(head)) = (terminal, head) {
            g::head_tree(&root, &head, omit)? == tree && g::commit(&root, "HEAD")? == head
        } else {
            id == expected
        };
        ensure!(
            valid,
            "양쪽 기준이 다릅니다. 같은 코드로 맞춘 뒤 다시 확인하세요."
        );
        let mut db = self.db()?;
        let tx = db.transaction()?;
        if terminal.is_some() {
            tx.execute(
                "INSERT INTO terminal_links VALUES(?,?,?)",
                params![
                    project,
                    peer,
                    g::snapshot_tree(&self.1, &root, &g::load_snapshot(&self.1, &id)?)?
                ],
            )?;
        }
        tx.execute(
            "INSERT INTO links(project,peer,root,authority,baseline,omitted) VALUES(?,?,?,?,?,?)",
            params![
                project,
                peer,
                root.to_str(),
                authority,
                id,
                serde_json::to_string(omit)?
            ],
        )
        .context("이미 연결한 프로젝트 또는 기기입니다.")?;
        let mode: String =
            tx.query_row("SELECT value FROM preferences WHERE name='mode'", [], |r| {
                r.get(0)
            })?;
        let profile = ProjectSettings {
            target_env: settings.target_env.unwrap_or(if terminal.is_some() {
                TargetEnv::VdiTerminal
            } else {
                TargetEnv::App
            }),
            delivery_mode: match settings.delivery_mode {
                Some(mode) => mode,
                None => serde_json::from_value(serde_json::Value::String(mode))?,
            },
            relay_peer: settings.relay_peer,
        };
        tx.execute(
            "INSERT INTO project_profiles VALUES(?,?,?)",
            params![project, peer, serde_json::to_string(&profile)?],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn raw_path(&self, id: &str) -> Result<PathBuf> {
        ensure!(package::uuid(id), "잘못된 패키지 ID입니다.");
        Ok(self.1.join("packets").join(format!("{id}.vdibridge")))
    }
    pub fn patch_path(&self, id: &str) -> Result<PathBuf> {
        ensure!(package::uuid(id), "잘못된 패키지 ID입니다.");
        Ok(self.1.join("patches").join(format!("{id}.patch")))
    }
    pub fn raw(&self, id: &str) -> Result<Vec<u8>> {
        let raw = package::bounded_file(&self.raw_path(id)?)?;
        let hash: String =
            self.db()?
                .query_row("SELECT digest FROM packets WHERE id=?", [id], |r| r.get(0))?;
        ensure!(
            sha256(&raw)? == hash,
            "보관된 패키지가 손상되었습니다. 원본을 확인하세요."
        );
        Ok(raw)
    }
    pub fn packet(&self, id: &str) -> Result<Packet> {
        Packet::decode(&self.raw(id)?)
    }
    fn persist(&self, raw: &[u8], p: &Packet) -> Result<()> {
        g::immutable(&self.raw_path(&p.m.id)?, raw)?;
        if p.m.kind == Kind::Patch {
            g::immutable(&self.patch_path(&p.m.id)?, &p.body)?;
        }
        Ok(())
    }
    fn record(
        db: &Connection,
        p: &Packet,
        raw: &[u8],
        direction: &str,
        status: &str,
        epoch: i64,
    ) -> Result<()> {
        let n = db.execute(
            "INSERT OR IGNORE INTO packets(id,status,digest,direction,epoch) VALUES(?,?,?,?,?)",
            params![p.m.id, status, sha256(raw)?, direction, epoch],
        )?;
        if n > 0 {
            log(db, &p.m.id, status)?;
        } else {
            let hash: String =
                db.query_row("SELECT digest FROM packets WHERE id=?", [&p.m.id], |r| {
                    r.get(0)
                })?;
            ensure!(
                hash == sha256(raw)?,
                "같은 패키지 ID에 다른 내용이 있습니다."
            );
        }
        Ok(())
    }
    pub fn receive(&self, raw: &[u8]) -> Result<String> {
        let p = Packet::decode(raw)?;
        crate::retention::safe_packet(self, &p.m.id)?;
        self.persist(raw, &p)?;
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::record(&tx, &p, raw, "in", "received", -1)?;
        tx.commit()?;
        drop(db);
        if p.m.kind == Kind::Receipt
            && p.m.recipient == self.device()?
            && self.role().map_err(anyhow::Error::msg)? == Role::Work
        {
            self.accept_receipt(&p)?;
        }
        Ok(p.m.id)
    }
    pub fn export(&self, e: &Export) -> Result<String> {
        self.work()?;

        let l = self.link(&e.project, &e.peer)?;
        let (_lock, l) = self.locked(l)?;
        let mut e = e.clone();
        e.selection.exclude.extend(l.omitted.clone());
        e.selection.exclude.sort();
        e.selection.exclude.dedup();
        e.selection.check()?;
        ensure!(
            e.kind != Kind::Receipt,
            "완료 코드는 적용을 확인한 뒤 만들어집니다."
        );
        let common = g::load_snapshot(&self.1, &l.baseline)?;
        let baseline = g::project(&common, &e.selection);
        let base = match e.range {
            Range::SinceSync => baseline.clone(),
            Range::CommitRange => g::at(&self.1, &l.root, &e.from, &e.selection)?,
            _ => g::at(&self.1, &l.root, "HEAD", &e.selection)?,
        };
        let target = match e.range {
            Range::Staged => g::staged(&self.1, &l.root, &e.selection)?,
            Range::CommitRange => g::at(&self.1, &l.root, &e.to, &e.selection)?,
            Range::SinceSync => {
                let mut tracked = e.selection.clone();
                // 이전에 전달한 새 파일은 원래 인덱스에 아직 없어도 공통 기준에 속한다.
                tracked.new_files.extend(
                    baseline
                        .keys()
                        .filter(|p| l.root.join(p).is_file())
                        .cloned(),
                );
                g::working(&self.1, &l.root, &tracked)?
            }
            Range::WorkingTree => g::working(&self.1, &l.root, &e.selection)?,
        };
        let files = g::changes(&base, &target);
        ensure!(!files.is_empty(), "선택한 범위에 새 변경이 없습니다.");
        let body = if e.kind == Kind::Patch {
            g::patch(&self.1, &l.root, &base, &target)?
        } else {
            let mut b = Vec::new();
            for f in &files {
                let a = f.after.as_ref().context("삭제는 패치로 내보내세요.")?;
                ensure!(
                    b.len() as u64 + a.bytes <= package::MAX_PACKAGE_BYTES,
                    "패키지가 64 MiB를 넘습니다."
                );
                b.extend(package::bounded_file(
                    &self.1.join("blobs").join(&a.sha256),
                )?);
            }
            b
        };
        let terminal = if l.terminal && e.kind == Kind::Patch {
            ensure!(e.selection.include.is_empty() && e.selection.exclude.iter().all(|x| l.omitted.contains(x)), "VDI에는 연결할 때 정한 제외 경로만 사용하세요. 일부 파일 패치는 전체 기준을 확인할 수 없습니다.");
            Some(Trees {
                base: g::snapshot_tree(&self.1, &l.root, &base)?,
                target: g::snapshot_tree(&self.1, &l.root, &target)?,
                peer: l.peer.clone(),
                imported: false,
            })
        } else {
            None
        };
        let m = Manifest {
            terminal,
            version: 1,
            kind: e.kind,
            project: l.project,
            sender: self.device()?,
            recipient: l.peer,
            id: uuid::Uuid::new_v4().to_string(),
            created: now(),
            scope: e.selection.scope().into(),
            range: e.range,
            selection: e.selection.clone(),
            anchor: g::snapshot_id(&baseline)?,
            epoch: l.epoch,
            base: g::save_snapshot(&self.1, &base)?,
            target: g::save_snapshot(&self.1, &target)?,
            files,
            bytes: body.len() as u64,
            payload_sha256: sha256(&body)?,
            receipt: None,
        };
        let raw = self.encode(&m, &body)?;
        let p = Packet::decode(&raw)?;
        self.persist(&raw, &p)?;
        let mut db = self.db()?;
        let tx = db.transaction()?;
        Self::record(&tx, &p, &raw, "out", "exported", l.epoch)?;
        tx.commit()?;
        Ok(m.id)
    }
    pub fn status(&self, id: &str) -> Result<String> {
        Ok(self
            .db()?
            .query_row("SELECT status FROM packets WHERE id=?", [id], |r| r.get(0))?)
    }
    pub fn copied(&self, id: &str, index: usize, count: usize) -> Result<()> {
        if count == 1 {
            return self.delivered(id);
        }
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT OR IGNORE INTO sent_chunks VALUES(?,?)",
            params![id, index],
        )?;
        let n: usize = tx.query_row(
            "SELECT count(*) FROM sent_chunks WHERE packet=?",
            [id],
            |r| r.get(0),
        )?;
        if n == count {
            Self::mark_delivery(&tx, id)?;
            tx.execute("DELETE FROM sent_chunks WHERE packet=?", [id])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn delivered(&self, id: &str) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        Self::mark_delivery(&tx, id)?;
        tx.commit()?;
        Ok(())
    }
    fn mark_delivery(tx: &Connection, id: &str) -> Result<()> {
        tx.execute("INSERT OR IGNORE INTO delivery VALUES(?)", [id])?;
        if tx.execute(
            "UPDATE packets SET status='waiting' WHERE id=? AND status='exported'",
            [id],
        )? > 0
        {
            log(tx, id, "delivered")?;
            log(tx, id, "waiting")?;
        } else {
            log(tx, id, "delivered")?;
        }
        Ok(())
    }
    pub fn incoming(&self, p: &Packet) -> Result<Link> {
        self.work()?;
        ensure!(
            p.m.kind != Kind::Receipt && p.m.recipient == self.device()?,
            "이 기기에서 적용할 패키지가 아닙니다."
        );
        if let Some(t) = p.m.terminal.as_ref().filter(|t| t.imported) {
            ensure!(
                p.m.sender == self.device()?,
                "이 Mac에서 검증한 VDI 패치만 적용할 수 있습니다."
            );
            let l = self.link(&p.m.project, &t.peer)?;
            ensure!(l.terminal, "VDI 터미널 연결을 확인하세요.");
            return Ok(l);
        }
        self.link(&p.m.project, &p.m.sender)
    }
    fn base(&self, l: &Link, m: &Manifest) -> Result<Snapshot> {
        let s = g::project(&g::load_snapshot(&self.1, &l.baseline)?, &m.selection);
        ensure!(
            g::snapshot_id(&s)? == m.anchor && l.epoch == m.epoch,
            "확인한 공통 기준과 패키지 기준이 다릅니다. 기준 이후 범위로 다시 내보내세요."
        );
        Ok(s)
    }
    fn materialize(&self, l: &Link, p: &Packet) -> Result<Vec<u8>> {
        let common = self.base(l, &p.m)?;
        ensure!(
            l.omitted.iter().all(|path| !p.m.selection.contains(path)),
            "패키지가 로컬 제외 범위와 겹칩니다."
        );
        let base = if p.m.base == p.m.anchor {
            common
        } else if self.1.join("snapshots").join(&p.m.base).is_file() {
            g::load_snapshot(&self.1, &p.m.base)?
        } else {
            let current = g::staged(&self.1, &l.root, &p.m.selection)?;
            ensure!(
                g::snapshot_id(&current)? == p.m.base,
                "지정한 커밋 범위의 시작 코드와 로컬 코드가 다릅니다."
            );
            g::save_snapshot(&self.1, &current)?;
            current
        };
        let (target, patch) = if p.m.kind == Kind::Patch {
            (
                g::validate_patch(&self.1, &l.root, &base, p)
                    .context("check_failed: 패치와 기준 내용을 확인하세요.")?,
                p.body.clone(),
            )
        } else {
            let mut t = base.clone();
            let mut rest = p.body.as_slice();
            for f in &p.m.files {
                ensure!(
                    base.get(&f.path) == f.before.as_ref(),
                    "파일의 이전 상태가 다릅니다."
                );
                let a = f.after.clone().context("파일 내용이 없습니다.")?;
                let (bytes, tail) = rest.split_at(a.bytes as usize);
                g::immutable(&self.1.join("blobs").join(&a.sha256), bytes)?;
                rest = tail;
                t.insert(f.path.clone(), a);
            }
            ensure!(
                g::snapshot_id(&t)? == p.m.target,
                "파일 목표 해시가 다릅니다."
            );
            let patch = g::patch(&self.1, &l.root, &base, &t)?;
            (t, patch)
        };
        g::save_snapshot(&self.1, &target)?;
        let path = self.patch_path(&p.m.id)?;
        if p.m.kind == Kind::Patch {
            ensure!(
                package::bounded_file(&path)? == patch,
                "저장된 패치 SHA-256이 다릅니다. 다시 가져오세요."
            );
        } else {
            g::immutable(&path, &patch)?;
        }
        Ok(patch)
    }
    fn state_to(&self, id: &str, status: &str) -> Result<()> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        if tx.execute(
            "UPDATE packets SET status=? WHERE id=? AND status!=?",
            params![status, id, status],
        )? > 0
        {
            log(&tx, id, status)?;
        }
        tx.commit()?;
        Ok(())
    }
    fn inspect(&self, l: &Link, p: &Packet, three: bool) -> Result<Vec<u8>> {
        g::clean(&l.root)?;
        let patch = self.materialize(l, p)?;
        let actual = g::staged(&self.1, &l.root, &p.m.selection)?;
        if three {
            g::has_originals(&self.1, &l.root, &p.m, &patch)?;
        } else {
            ensure!(
                g::snapshot_id(&actual)? == p.m.base,
                "로컬 코드가 기준과 다릅니다. 양쪽 변경을 검토하세요."
            );
        }
        g::apply_bytes(&l.root, &patch, true, three)
            .context("check_failed: 패치 검사를 통과하지 못했습니다.")?;
        Ok(patch)
    }
    pub fn check(&self, id: &str, three: bool) -> Result<()> {
        let p = self.packet(id)?;
        let l = self.incoming(&p)?;
        let (_lock, l) = self.locked(l)?;
        ensure!(
            matches!(self.status(id)?.as_str(), "received" | "checked" | "failed"),
            "이미 적용했거나 복구가 필요한 패키지입니다."
        );
        if let Err(e) = self.inspect(&l, &p, three) {
            self.state_to(id, "failed")?;
            return Err(e);
        }
        self.state_to(id, "checked")
    }
    pub fn apply(&self, id: &str, three: bool) -> Result<String> {
        let p = self.packet(id)?;
        let l = self.incoming(&p)?;
        let (_lock, l) = self.locked(l)?;
        if let Some(ack) = self.applied_result(&p)? {
            return Ok(ack);
        }
        ensure!(
            self.status(id)? == "checked",
            "적용하기 전에 패키지를 다시 검사하세요."
        );
        let patch = self.inspect(&l, &p, three)?;
        self.state_to(id, "applying")?;
        if let Err(e) = g::apply_bytes(&l.root, &patch, false, three) {
            if !g::git(&l.root, &["ls-files", "-u", "-z"])?.is_empty() {
                self.state_to(id, "conflict_files_created")?;
                bail!(
                    "conflict_files_created: 충돌 파일을 확인하세요. {}",
                    g::line(&l.root, &["diff", "--name-only", "--diff-filter=U"])?
                );
            }
            self.state_to(id, "recovery")?;
            return Err(e);
        }
        let result = self.finish(&l, &p);
        if result.is_err() {
            self.state_to(id, "recovery")?;
        }
        result
    }
    pub fn ack(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .db()?
            .query_row("SELECT ack FROM packets WHERE id=?", [id], |r| r.get(0))?)
    }
    fn applied_result(&self, p: &Packet) -> Result<Option<String>> {
        if p.m.terminal.as_ref().is_some_and(|t| t.imported) && self.status(&p.m.id)? == "applied" {
            return Ok(Some(p.m.id.clone()));
        }
        self.ack(&p.m.id)
    }
    fn matches_target(&self, l: &Link, m: &Manifest) -> Result<bool> {
        let mut selection = m.selection.clone();
        selection.new_files.clear();
        let staged = g::staged(&self.1, &l.root, &selection)?;
        if g::snapshot_id(&staged)? != m.target {
            return Ok(false);
        }
        for f in &m.files {
            if f.after.is_none() && l.root.join(&f.path).symlink_metadata().is_ok() {
                return Ok(false);
            }
        }
        Ok(g::snapshot_id(&g::working(&self.1, &l.root, &selection)?)? == m.target)
    }
    fn advance(&self, l: &Link, m: &Manifest) -> Result<String> {
        let mut common = g::load_snapshot(&self.1, &l.baseline)?;
        self.base(l, m)?;
        common.retain(|p, _| !m.selection.contains(p));
        common.extend(g::load_snapshot(&self.1, &m.target)?);
        g::save_snapshot(&self.1, &common)
    }
    fn finish(&self, l: &Link, p: &Packet) -> Result<String> {
        if let Some(ack) = self.applied_result(p)? {
            return Ok(ack);
        }
        ensure!(
            self.matches_target(l, &p.m)?,
            "목표 상태와 다릅니다. 파일과 인덱스를 확인하세요."
        );
        let base = self.advance(l, &p.m)?;
        if let Some(t) = p.m.terminal.as_ref().filter(|t| t.imported) {
            let mut db = self.db()?;
            let tx = db.transaction()?;
            ensure!(tx.execute("UPDATE links SET baseline=?,epoch=epoch+1 WHERE project=? AND peer=? AND epoch=?",params![base,l.project,l.peer,l.epoch])?==1,"기준이 변경되었습니다.");
            tx.execute(
                "UPDATE terminal_links SET tree=? WHERE project=? AND peer=?",
                params![t.target, l.project, l.peer],
            )?;
            tx.execute("UPDATE packets SET status='applied' WHERE id=?", [&p.m.id])?;
            log(&tx, &p.m.id, "applied")?;
            tx.commit()?;
            return Ok(p.m.id.clone());
        }
        let mut m = p.m.clone();
        m.kind = Kind::Receipt;
        m.receipt = Some(Ack {
            package: m.id.clone(),
            manifest_sha256: p.manifest_hash.clone(),
        });
        m.id = uuid::Uuid::new_v4().to_string();
        std::mem::swap(&mut m.sender, &mut m.recipient);
        m.created = now();
        m.files.clear();
        m.bytes = 0;
        m.payload_sha256 = sha256(&[])?;
        let raw = self.encode(&m, &[])?;
        let receipt = Packet::decode(&raw)?;
        self.persist(&raw, &receipt)?;
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            tx.execute(
                "UPDATE links SET baseline=?,epoch=epoch+1 WHERE project=? AND peer=? AND epoch=?",
                params![base, l.project, l.peer, l.epoch]
            )? == 1,
            "기준이 변경되었습니다. 다시 확인하세요."
        );
        Self::record(&tx, &receipt, &raw, "receipt", "receipt", l.epoch)?;
        tx.execute(
            "UPDATE packets SET status='applied',ack=? WHERE id=?",
            [&m.id, &p.m.id],
        )?;
        log(&tx, &p.m.id, "applied")?;
        tx.commit()?;
        Ok(m.id)
    }
    pub fn verify(&self, id: &str) -> Result<String> {
        let p = self.packet(id)?;
        let l = self.incoming(&p)?;
        let (_lock, l) = self.locked(l)?;
        if let Some(a) = self.applied_result(&p)? {
            return Ok(a);
        }
        ensure!(
            matches!(
                self.status(id)?.as_str(),
                "checked" | "applying" | "recovery" | "conflict_files_created"
            ),
            "먼저 패키지 내용을 검사하세요."
        );
        self.materialize(&l, &p)?;
        self.finish(&l, &p)
    }
    pub fn recover(&self) -> Result<()> {
        if self.role().map_err(anyhow::Error::msg)? == Role::Relay {
            return Ok(());
        }
        let ids: Vec<String> = {
            let db = self.db()?;
            let mut q = db.prepare("SELECT id FROM packets WHERE status='applying'")?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for id in ids {
            let p = self.packet(&id)?;
            let l = self.incoming(&p)?;
            if !l.root.is_dir() {
                self.state_to(&id, "recovery")?;
                continue;
            }
            let Ok((_lock, l)) = self.locked(l) else {
                continue;
            };
            if self.status(&id)? != "applying" {
                continue;
            }
            if self.finish(&l, &p).is_err() {
                let base = g::clean(&l.root).is_ok()
                    && g::staged(&self.1, &l.root, &p.m.selection)
                        .and_then(|s| g::snapshot_id(&s))
                        .is_ok_and(|s| s == p.m.base);
                self.state_to(&id, if base { "checked" } else { "recovery" })?;
            }
        }
        Ok(())
    }
    pub fn accept_receipt(&self, p: &Packet) -> Result<()> {
        self.work()?;
        let a = p.m.receipt.as_ref().context("완료 코드가 아닙니다.")?;
        let orig = self.packet(&a.package)?;
        ensure!(
            orig.m.kind != Kind::Receipt
                && orig.m.sender == self.device()?
                && p.m.recipient == orig.m.sender
                && p.m.sender == orig.m.recipient
                && p.m.project == orig.m.project
                && orig.manifest_hash == a.manifest_sha256
                && orig.m.target == p.m.target
                && orig.m.anchor == p.m.anchor
                && orig.m.epoch == p.m.epoch
                && orig.m.base == p.m.base
                && orig.m.scope == p.m.scope
                && orig.m.selection == p.m.selection
                && orig.m.range == p.m.range,
            "완료 코드의 프로젝트, 기기 또는 패키지가 맞지 않습니다."
        );
        ensure!(
            orig.m.terminal.is_none(),
            "VDI 터미널 연결은 VDI에서 나온 완료 코드를 붙여 넣으세요."
        );
        self.confirm_delivery(&orig)
    }
    pub(crate) fn confirm_delivery(&self, orig: &Packet) -> Result<()> {
        let id = &orig.m.id;
        let l = self.link(&orig.m.project, &orig.m.recipient)?;
        let (_lock, l) = self.locked(l)?;
        let (status, epoch): (String, i64) = self.db()?.query_row(
            "SELECT status,epoch FROM packets WHERE id=? AND direction='out'",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if matches!(status.as_str(), "synced" | "partial" | "late") {
            return Ok(());
        }
        if epoch != l.epoch {
            self.state_to(id, "late")?;
            return Ok(());
        }
        let base = self.advance(&l, &orig.m)?;
        let status = if orig.m.scope == "full" || orig.m.terminal.is_some() {
            "synced"
        } else {
            "partial"
        };
        let mut db = self.db()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            tx.execute(
                "UPDATE links SET baseline=?,epoch=epoch+1 WHERE project=? AND peer=? AND epoch=?",
                params![base, l.project, l.peer, epoch]
            )? == 1,
            "기준점이 변경되었습니다."
        );
        if let Some(t) = &orig.m.terminal {
            tx.execute(
                "UPDATE terminal_links SET tree=? WHERE project=? AND peer=?",
                params![t.target, l.project, l.peer],
            )?;
            log(&tx, id, "VDI 완료 코드 수동 반영")?;
        }
        tx.execute("UPDATE packets SET status=? WHERE id=?", [status, id])?;
        log(&tx, id, status)?;
        tx.commit()?;
        Ok(())
    }
    pub fn list(&self, history: bool, offset: usize) -> Result<Vec<(String, String)>> {
        let db = self.db()?;
        let query = if history {
            "SELECT item,status FROM (SELECT h.package AS item,h.status,t.created,h.seq FROM history h JOIN history_time t ON h.seq=t.seq UNION ALL SELECT 'net:'||item,status,created,seq FROM netlog) ORDER BY created DESC,seq DESC LIMIT 50 OFFSET ?"
        } else {
            "SELECT id,status FROM packets WHERE status!='archived' ORDER BY rowid DESC LIMIT 50 OFFSET ?"
        };
        let mut q = db.prepare(query)?;
        let rows = q.query_map([offset], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

impl Store {
    pub fn command(
        &self,
        id: &str,
        shell: crate::shell_cmd::Shell,
        action: crate::shell_cmd::Action,
        message: &str,
    ) -> Result<String> {
        use crate::shell_cmd::{generate, Action};
        let p = self.packet(id)?;
        let l = self.incoming(&p)?;
        let (_lock, l) = self.locked(l)?;
        ensure!(
            p.m.kind == Kind::Patch,
            "원본 패치가 있는 패키지에서 명령을 복사하세요."
        );
        let path = self.patch_path(id)?;
        ensure!(
            sha256(&package::bounded_file(&path)?)? == p.m.payload_sha256,
            "저장된 패치 해시가 다릅니다."
        );
        match action {
            Action::Apply | Action::Check => {
                ensure!(self.status(id)? == "checked", "먼저 검사하세요.");
                self.inspect(&l, &p, false)?;
            }
            Action::Commit => {
                g::commit_files(&l.root, &p.m)?;
                ensure!(
                    self.applied_result(&p)?.is_some() && self.matches_target(&l, &p.m)?,
                    "적용 결과를 확인한 뒤 커밋하세요."
                );
            }
            Action::Review => {}
        }
        generate(
            shell,
            action,
            crate::shell_cmd::Target {
                repo: &l.root,
                patch: &path,
                hash: &p.m.payload_sha256,
                branch: &g::branch(&l.root)?,
                tree: &g::line(&l.root, &["write-tree"])?,
            },
            message,
        )
    }
    pub fn git_action(&self, id: &str, action: &str, message: &str) -> Result<String> {
        let p = self.packet(id)?;
        let l = self.incoming(&p)?;
        let (_lock, l) = self.locked(l)?;
        match action {
            "review" => g::line(
                &l.root,
                &["diff", "--cached", "--no-ext-diff", "--no-textconv"],
            ),
            "commit" => {
                g::commit_files(&l.root, &p.m)?;
                ensure!(
                    !message.trim().is_empty()
                        && self.applied_result(&p)?.is_some()
                        && self.matches_target(&l, &p.m)?,
                    "적용 결과와 메시지를 확인하세요."
                );
                g::line(
                    &l.root,
                    &["-c", "user.useConfigOnly=true", "commit", "-m", message],
                )
            }
            "push" => {
                ensure!(
                    self.applied_result(&p)?.is_some(),
                    "적용 결과를 먼저 확인하세요."
                );
                g::clean(&l.root)?;
                ensure!(
                    self.matches_target(&l, &p.m)?,
                    "현재 코드가 확인한 목표와 다릅니다."
                );
                let (remote, reference) = g::upstream(&l.root)?;
                g::line(
                    &l.root,
                    &[
                        "push",
                        "--no-follow-tags",
                        "--",
                        &remote,
                        &format!("HEAD:{reference}"),
                    ],
                )
            }
            _ => bail!("지원하지 않는 Git 작업입니다."),
        }
    }
}
