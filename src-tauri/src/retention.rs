use crate::{git_engine, package, state::Store, sync::now, transport::files};
use anyhow::{ensure, Context, Result};
use cap_fs_ext::DirExt;
use cap_std::fs::Dir;
use rusqlite::params;
use std::{
    collections::HashSet,
    fs::File,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub fn guard(s: &Store, name: &str, exclusive: bool) -> Result<File> {
    let f = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(s.1.join(name))?;
    if exclusive {
        f.try_lock()
    } else {
        f.try_lock_shared()
    }
    .context("다른 작업이 진행 중입니다. 잠시 뒤 다시 시도하세요.")?;
    Ok(f)
}
pub fn settings(s: &Store, days: u32, bytes: u64) -> Result<()> {
    ensure!(
        (1..=3650).contains(&days) && (1 << 20..=1u64 << 40).contains(&bytes),
        "보관 기간은 1~3650일, 용량은 1 MiB~1 TiB로 설정하세요."
    );
    s.db()?.execute(
        "UPDATE retention SET days=?,bytes=? WHERE id=1",
        params![days, bytes],
    )?;
    Ok(())
}
#[derive(Debug)]
struct Item {
    time: u64,
    size: u64,
    path: PathBuf,
}
fn walk(dir: &Path, v: &mut Vec<Item>) -> Result<()> {
    if !dir.try_exists()? {
        return Ok(());
    }
    enumerate(&files::root(dir)?, dir, v)
}
fn enumerate(dir: &Dir, path: &Path, v: &mut Vec<Item>) -> Result<()> {
    for entry in dir.entries()? {
        let n = entry?.file_name();
        let n = n.to_str().context("보관 파일의 이름을 확인하세요.")?;
        let m = dir.symlink_metadata(n)?;
        #[cfg(windows)]
        {
            use cap_std::fs::MetadataExt;
            ensure!(
                m.file_attributes() & 0x400 == 0,
                "보관 폴더의 재분석 지점을 확인하세요."
            );
        }
        ensure!(m.is_dir() || m.is_file(), "보관 폴더의 링크를 확인하세요.");
        let p = path.join(n);
        if m.is_dir() {
            enumerate(&dir.open_dir_nofollow(n)?, &p, v)?;
        } else {
            v.push(Item {
                time: m
                    .modified()?
                    .into_std()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                size: m.len(),
                path: p,
            });
        }
    }
    Ok(())
}
fn unlink(path: &Path) -> Result<()> {
    let parent = files::root(path.parent().context("보관 위치가 없습니다.")?)?;
    parent.remove_file(path.file_name().context("보관 파일 이름이 없습니다.")?)?;
    Ok(())
}
pub fn used(dir: &Path) -> Result<u64> {
    let mut v = Vec::new();
    walk(dir, &mut v)?;
    Ok(v.iter().map(|i| i.size).sum())
}
pub fn cleanup(s: &Store) -> Result<serde_json::Value> {
    let _guard = guard(s, "maintenance.lock", true)?;
    let (days, cap): (u64, u64) =
        s.db()?
            .query_row("SELECT days,bytes FROM retention", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
    let cutoff = now().saturating_sub(days * 86400);
    let mut files = Vec::new();
    for dir in ["packets", "patches", "snapshots", "blobs", "parts", "inbox"] {
        walk(&s.1.join(dir), &mut files)?;
    }
    let roots = s.storage_roots()?;
    for root in roots.iter().skip(1) {
        s.validate_storage(root)?;
        walk(&root.join("inbox"), &mut files)?;
        walk(&root.join("parts"), &mut files)?;
    }
    files.sort_by_key(|i| i.time);
    let mut size: u64 = files.iter().map(|i| i.size).sum();
    let start = size;
    let mut protected = HashSet::new();
    for link in s.links()? {
        protected.insert(link.baseline);
    }
    let inflight: HashSet<PathBuf> = {
        let db = s.db()?;
        let mut q=db.prepare("SELECT l.root,json_extract(t.manifest,'$['||c.idx||'].path'),c.name FROM (SELECT id,idx,name FROM completed_files UNION SELECT id,idx,name FROM publishing) c JOIN transfers t ON t.id=c.id JOIN transfer_location l ON l.id=t.id WHERE t.status NOT IN ('complete','rejected','cancelled')")?;
        let paths = q
            .query_map([], |r| {
                let root: String = r.get(0)?;
                let path: String = r.get(1)?;
                let name: String = r.get(2)?;
                Ok(Path::new(&root)
                    .join("inbox")
                    .join(path)
                    .with_file_name(name))
            })?
            .collect::<rusqlite::Result<_>>()?;
        paths
    };
    let mut kept_packets = HashSet::new();
    for i in files
        .iter()
        .filter(|i| i.path.parent() == Some(s.1.join("packets").as_path()))
    {
        let id = i
            .path
            .file_stem()
            .and_then(|n| n.to_str())
            .context("패키지 이름을 확인하세요.")?;
        let status = s.status(id)?;
        let owes_receipt:bool=s.db()?.query_row("SELECT EXISTS(SELECT 1 FROM packets p WHERE (p.id=? OR p.ack=?) AND p.ack IS NOT NULL AND NOT EXISTS(SELECT 1 FROM delivery WHERE packet=p.ack))",[id,id],|r|r.get(0))?;
        let pending = owes_receipt
            || matches!(
                status.as_str(),
                "exported"
                    | "waiting"
                    | "applying"
                    | "recovery"
                    | "conflict_files_created"
                    | "checked"
            );
        if pending || (status != "archived" && i.time >= cutoff && size <= cap) {
            let p = s.packet(id)?;
            protected.extend([p.m.base, p.m.target, p.m.anchor]);
            kept_packets.insert(id.to_owned());
        } else {
            s.db()?
                .execute("UPDATE packets SET status='archived' WHERE id=?", [id])?;
            unlink(&i.path)?;
            size -= i.size;
        }
    }
    let mut blobs = HashSet::new();
    for i in files
        .iter()
        .filter(|i| i.path.parent() == Some(s.1.join("snapshots").as_path()))
    {
        let id = i
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .context("스냅샷 이름을 확인하세요.")?;
        if protected.contains(id) || (i.time >= cutoff && size <= cap) {
            blobs.extend(
                git_engine::load_snapshot(&s.1, id)?
                    .into_values()
                    .map(|b| b.sha256),
            );
        } else {
            unlink(&i.path)?;
            size -= i.size;
        }
    }
    for i in &files {
        let rel = roots
            .iter()
            .find_map(|root| i.path.strip_prefix(root).ok())
            .context("관리하는 보관 폴더를 확인하세요.")?;
        let cat = rel.components().next().unwrap().as_os_str();
        let name = i.path.file_name().unwrap().to_string_lossy();
        let remove = if cat == "patches" {
            name.strip_suffix(".patch")
                .is_some_and(|id| !kept_packets.contains(id))
        } else if cat == "packets"
            || cat == "snapshots"
            || (cat == "blobs" && blobs.contains(&*name))
        {
            false
        } else if cat == "parts" {
            let id = name.split_at_checked(36).map(|p| p.0).unwrap_or("");
            let protected:bool=s.db()?.query_row("SELECT EXISTS(SELECT 1 FROM transfers WHERE id=? AND status NOT IN ('complete','cancelled','rejected'))",[id],|r|r.get(0))?;
            !protected && (i.time < cutoff || size > cap)
        } else {
            i.time < cutoff || size > cap
        };
        if remove && !inflight.contains(&i.path) {
            unlink(&i.path)?;
            size -= i.size;
        }
    }
    let mut db = s.db()?;
    let tx = db.transaction()?;
    // Keep live transfer manifests and charge terminal manifests and history by UTF-8 byte length.
    tx.execute_batch("CREATE TEMP VIEW IF NOT EXISTS transfer_usage AS
        SELECT id,status,updated,length(CAST(id||peer||direction||manifest||source||status||detail||policy AS BLOB))+32 AS bytes FROM transfers;
        CREATE TEMP VIEW IF NOT EXISTS journal_usage AS
        SELECT 'history' AS kind,h.seq AS item,t.created,length(CAST(h.package||h.status AS BLOB))+16 AS bytes FROM history h JOIN history_time t ON h.seq=t.seq
        UNION ALL SELECT 'netlog',seq,created,length(CAST(item||status AS BLOB))+16 FROM netlog
        UNION ALL SELECT 'transfer',id,updated,bytes FROM transfer_usage WHERE status IN ('complete','cancelled','rejected');
        CREATE TEMP TABLE IF NOT EXISTS expired(kind TEXT,item,PRIMARY KEY(kind,item)); DELETE FROM expired;")?;
    let live:u64=tx.query_row("SELECT COALESCE(SUM(bytes),0) FROM transfer_usage WHERE status NOT IN ('complete','cancelled','rejected')",[],|r|r.get(0))?;
    let available = cap.saturating_sub(size + live);
    let before: u64 = tx.query_row(
        "SELECT COALESCE(SUM(bytes),0) FROM journal_usage",
        [],
        |r| r.get(0),
    )?;
    tx.execute("INSERT INTO expired SELECT kind,item FROM
        (SELECT *,SUM(bytes) OVER(ORDER BY created DESC,kind,item DESC ROWS UNBOUNDED PRECEDING) AS used FROM journal_usage)
        WHERE used>? OR created<?",params![available,cutoff])?;
    tx.execute_batch(
        "DELETE FROM history WHERE seq IN (SELECT item FROM expired WHERE kind='history');
        DELETE FROM netlog WHERE seq IN (SELECT item FROM expired WHERE kind='netlog');
        DELETE FROM transfers WHERE id IN (SELECT item FROM expired WHERE kind='transfer');
        DELETE FROM completed_files WHERE id NOT IN (SELECT id FROM transfers);",
    )?;
    let after: u64 = tx.query_row(
        "SELECT COALESCE(SUM(bytes),0) FROM journal_usage",
        [],
        |r| r.get(0),
    )?;
    tx.execute(
        "DELETE FROM publishing WHERE id NOT IN (SELECT id FROM transfers)",
        [],
    )?;
    tx.execute(
        "DELETE FROM skipped_files WHERE id NOT IN (SELECT id FROM transfers)",
        [],
    )?;
    tx.execute(
        "DELETE FROM transfer_location WHERE id NOT IN (SELECT id FROM transfers)",
        [],
    )?;
    tx.execute(
        "DELETE FROM history_time WHERE seq NOT IN (SELECT seq FROM history)",
        [],
    )?;
    tx.commit()?;
    if before > after {
        db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
    }
    Ok(
        serde_json::json!({"freed":start-size+before-after,"remaining":size+live+after,"over":(size+live+after).saturating_sub(cap)}),
    )
}
pub fn safe_packet(s: &Store, id: &str) -> Result<()> {
    ensure!(package::uuid(id), "패키지 ID가 잘못되었습니다.");
    let archived: bool = s.db()?.query_row(
        "SELECT EXISTS(SELECT 1 FROM packets WHERE id=? AND status='archived')",
        [id],
        |r| r.get(0),
    )?;
    ensure!(
        !archived,
        "보관 기간이 지난 패키지입니다. 새 패키지를 요청하세요."
    );
    Ok(())
}
