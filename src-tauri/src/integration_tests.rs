use crate::{
    git_engine as g,
    models::*,
    package::{sha256, Packet},
    shell_cmd::{Action, Shell},
    state::Store,
    sync::Export,
    transport,
};
use anyhow::{ensure, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;
struct Device {
    s: Store,
    repo: PathBuf,
}
impl Device {
    fn new(dir: &Path, name: &str) -> Result<Self> {
        let dir = dir.join(name);
        let repo = dir.join(if cfg!(windows) {
            "한 글 ' $` (repo)"
        } else {
            "한 글 ' \" $` (repo)"
        });
        fs::create_dir_all(&repo)?;
        g::git(&repo, &["init", "-q", "--template="])?;
        g::git(&repo, &["config", "user.name", name])?;
        g::git(&repo, &["config", "user.email", "local@example.invalid"])?;
        g::git(&repo, &["config", "commit.gpgSign", "false"])?;
        g::git(&repo, &["config", "core.autocrlf", "false"])?;
        fs::write(repo.join("문서 a"), "base\n")?;
        fs::write(repo.join("other"), "other\n")?;
        g::git(&repo, &["add", "."])?;
        g::git(&repo, &["commit", "-qm", name])?;
        let data = dir.join(if cfg!(windows) {
            "앱 ' $` (data)"
        } else {
            "앱 ' \" $` (data)"
        });
        fs::create_dir(&data)?;
        Ok(Self {
            s: Store::open(&data)?,
            repo: dunce::canonicalize(repo)?,
        })
    }
    fn spec(&self, peer: &Device) -> Result<Export> {
        Ok(Export {
            project: "demo".into(),
            peer: peer.s.device()?,
            range: Range::SinceSync,
            selection: Selection::default(),
            from: "".into(),
            to: "".into(),
            kind: Kind::Patch,
        })
    }
    fn send(&self, peer: &Device, e: &Export) -> Result<String> {
        let id = self.s.export(e)?;
        let raw = self.s.raw(&id)?;
        peer.s.receive(&raw)?;
        Ok(id)
    }
    fn apply(&self, peer: &Device, id: &str) -> Result<String> {
        self.s.check(id, false)?;
        let ack = self.s.apply(id, false)?;
        peer.s.receive(&self.s.raw(&ack)?)?;
        Ok(ack)
    }
    fn commit(&self) -> Result<()> {
        g::git(&self.repo, &["commit", "-qm", "검토 완료"])?;
        Ok(())
    }
}
fn pair() -> Result<(TempDir, Device, Device)> {
    let tmp = TempDir::new()?;
    let a = Device::new(tmp.path(), "A")?;
    let b = Device::new(tmp.path(), "B")?;
    assert_ne!(
        g::line(&a.repo, &["rev-parse", "HEAD"])?,
        g::line(&b.repo, &["rev-parse", "HEAD"])?
    );
    let (_, base) = a.s.candidate(&a.repo, &[])?;
    assert!(b
        .s
        .connect(&b.repo, "demo", &a.s.device()?, "GitLab", "wrong", &[])
        .is_err());
    b.s.connect(&b.repo, "demo", &a.s.device()?, "GitLab", &base, &[])?;
    a.s.connect(&a.repo, "demo", &b.s.device()?, "GitHub", &base, &[])?;
    Ok((tmp, a, b))
}
#[test]
fn offline_reverse_and_receipt_replay() -> Result<()> {
    let (_t, a, b) = pair()?;
    let e = a.spec(&b)?;
    fs::write(a.repo.join("문서 a"), "first\n")?;
    let original = a.s.link("demo", &e.peer)?.baseline;
    let id = a.send(&b, &e)?;
    a.s.delivered(&id)?;
    assert_eq!(a.s.link("demo", &e.peer)?.baseline, original);
    let head = g::line(&b.repo, &["rev-parse", "HEAD"])?;
    let ack = b.apply(&a, &id)?;
    assert_eq!(g::line(&b.repo, &["rev-parse", "HEAD"])?, head);
    assert!(!g::git(&b.repo, &["diff", "--cached", "--name-only"])?.is_empty());
    b.commit()?;
    assert_eq!(b.s.apply(&id, false)?, ack);
    a.s.receive(&b.s.raw(&ack)?)?;
    assert_eq!(a.s.status(&id)?, "synced");
    g::git(&a.repo, &["add", "--", "문서 a"])?;
    a.commit()?;
    fs::write(b.repo.join("other"), "gitlab pull\n")?;
    g::git(&b.repo, &["add", "other"])?;
    b.commit()?;
    let back = b.send(&a, &b.spec(&a)?)?;
    a.apply(&b, &back)?;
    a.commit()?;
    assert!(a.s.export(&e).is_err());
    fs::write(a.repo.join("문서 a"), "third\n")?;
    let third = a.send(&b, &e)?;
    let p = a.s.packet(&third)?;
    assert_eq!(p.m.files.len(), 1);
    assert_eq!(p.m.files[0].path, "문서 a");
    b.apply(&a, &third)?;
    Ok(())
}
#[cfg(target_os = "macos")]
#[test]
fn zsh_manual_apply_commit_and_verification() -> Result<()> {
    let (_t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "manual\n")?;
    let id = a.s.export(&a.spec(&b)?)?;
    let mut clipboard = transport::envelope(&a.s.raw(&id)?, false, 0)?.0;
    b.s.receive(&transport::assemble(&clipboard)?)?;
    let patch = b.s.patch_path(&id)?;
    let bytes = fs::read(&patch)?;
    b.s.check(&id, false)?;
    assert!(b.s.verify(&id).is_err());
    clipboard = b.s.command(&id, Shell::Zsh, Action::Apply, "")?;
    assert!(transport::assemble(&clipboard).is_err());
    assert_eq!(fs::read(&patch)?, bytes);
    let cmd = clipboard;
    assert_eq!(b.s.status(&id)?, "checked");
    let zsh = |s: &str| -> Result<bool> {
        Ok(Command::new("zsh")
            .args(["-fc", s])
            .output()?
            .status
            .success())
    };
    {
        let _lock = g::lock(&b.repo)?;
        assert!(!zsh(&cmd)?, "별도 zsh 프로세스도 저장소 락을 지켜야 한다");
    }
    let bad_patch = String::from_utf8(bytes.clone())?.replace("-other", "-missing");
    fs::write(&patch, &bad_patch)?;
    let check_fails = cmd.replace(&sha256(&bytes)?, &sha256(bad_patch.as_bytes())?);
    assert!(!zsh(&check_fails)?);
    g::clean(&b.repo)?;
    assert_eq!(fs::read(b.repo.join("other"))?, b"other\n");
    fs::remove_file(&patch)?;
    assert!(!zsh(&cmd)?);
    fs::write(&patch, b"bad")?;
    assert!(!zsh(&cmd)?);
    assert!(b.s.command(&id, Shell::Zsh, Action::Apply, "").is_err());
    fs::write(&patch, &bytes)?;
    fs::write(b.repo.join("new"), "preserve")?;
    assert!(!zsh(&cmd)?);
    fs::remove_file(b.repo.join("new"))?;
    let ps = b.s.command(&id, Shell::PowerShell, Action::Apply, "")?;
    for word in [
        "$LASTEXITCODE",
        "Get-BridgeFileHash $patch",
        "'--check'",
        "'--index'",
        "''",
        "GetFullPath",
        "--untracked-files=all",
    ] {
        assert!(ps.contains(word), "{word}");
    }
    assert!(zsh(&cmd)?);
    assert_eq!(fs::read(patch)?, bytes);
    assert_eq!(b.s.status(&id)?, "checked");
    let ack = b.s.verify(&id)?;
    assert_eq!(b.s.status(&id)?, "applied");
    let msg = "검토 완료 ' \" $` (메시지)";
    assert!(zsh(&b.s.command(&id, Shell::Zsh, Action::Commit, msg)?)?);
    assert_eq!(g::line(&b.repo, &["log", "-1", "--format=%s"])?, msg);
    a.s.receive(&b.s.raw(&ack)?)?;
    Ok(())
}
#[test]
fn ranges_rename_binary_partial_and_delayed_receipt() -> Result<()> {
    let (_t, a, b) = pair()?;
    let mut e = a.spec(&b)?;
    fs::rename(a.repo.join("other"), a.repo.join("새 이름"))?;
    fs::write(a.repo.join("blob"), [0, 255, 1, 3])?;
    fs::write(a.repo.join(".env.local"), "hidden")?;
    fs::write(a.repo.join("문서 a"), "staged\n")?;
    g::git(&a.repo, &["add", "문서 a"])?;
    fs::write(a.repo.join("문서 a"), "unstaged\n")?;
    let index = a.repo.join(".git/index");
    let before = fs::read(&index)?;
    e.range = Range::Staged;
    let staged = a.s.export(&e)?;
    assert_eq!(a.s.packet(&staged)?.m.files.len(), 1);
    e.range = Range::WorkingTree;
    e.selection.new_files = vec!["새 이름".into(), "blob".into(), ".env.local".into()];
    let all = a.send(&b, &e)?;
    let p = a.s.packet(&all)?;
    let diff = String::from_utf8_lossy(&p.body);
    assert!(diff.contains("rename from") && diff.contains("GIT binary patch"));
    assert!(!diff.contains(".env"));
    assert_eq!(fs::read(&index)?, before);
    e.selection.include = vec!["문서 a".into()];
    let partial = a.send(&b, &e)?;
    let ack = b.apply(&a, &partial)?;
    assert_eq!(a.s.status(&partial)?, "partial");
    b.commit()?;
    // 같은 기준에서 생성한 다른 패키지의 늦은 영수증은 기준을 되돌리지 않는다.
    let old = a.s.packet(&all)?;
    let mut late = b.s.packet(&ack)?.m;
    late.id = uuid::Uuid::new_v4().to_string();
    late.anchor = old.m.anchor;
    late.epoch = old.m.epoch;
    late.base = old.m.base;
    late.target = old.m.target;
    late.scope = old.m.scope;
    late.selection = old.m.selection;
    late.receipt = Some(Ack {
        package: all.clone(),
        manifest_sha256: old.manifest_hash,
    });
    let baseline = a.s.link("demo", &e.peer)?.baseline;
    a.s.receive(&b.s.encode(&late, &[])?)?;
    assert_eq!(a.s.status(&all)?, "late");
    assert_eq!(a.s.link("demo", &e.peer)?.baseline, baseline);
    g::git(&a.repo, &["add", "--", "문서 a"])?;
    a.commit()?;
    e.range = Range::CommitRange;
    e.from = "HEAD~1".into();
    e.to = "HEAD".into();
    assert!(a.s.export(&e).is_ok());
    Ok(())
}
#[test]
fn dirty_corrupt_check_and_restart() -> Result<()> {
    let (_t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "next\n")?;
    let id = a.send(&b, &a.spec(&b)?)?;
    fs::write(b.repo.join("other"), "staged")?;
    g::git(&b.repo, &["add", "other"])?;
    fs::write(b.repo.join("other"), "dirty")?;
    let old = fs::read(b.repo.join(".git/index"))?;
    assert!(b.s.check(&id, false).is_err());
    assert_eq!(fs::read(b.repo.join(".git/index"))?, old);
    assert_eq!(fs::read(b.repo.join("other"))?, b"dirty");
    g::git(
        &b.repo,
        &[
            "restore",
            "--source=HEAD",
            "--staged",
            "--worktree",
            "other",
        ],
    )?;
    b.s.check(&id, false)?;
    let path = b.s.patch_path(&id)?;
    fs::write(&path, "broken")?;
    assert!(b.s.apply(&id, false).is_err());
    let packet = b.s.packet(&id)?;
    fs::write(&path, &packet.body)?;
    b.s.db()?
        .execute("UPDATE packets SET status='applying' WHERE id=?", [&id])?;
    Store::open(&b.s.1)?.recover()?;
    assert_eq!(b.s.status(&id)?, "checked");
    b.s.db()?
        .execute("UPDATE packets SET status='applying' WHERE id=?", [&id])?;
    g::git(&b.repo, &["apply", "--index", "--", path.to_str().unwrap()])?;
    Store::open(&b.s.1)?.recover()?;
    assert_eq!(b.s.status(&id)?, "applied");
    assert!(b.s.ack(&id)?.is_some());
    Ok(())
}
#[test]
fn clipboard_assembly_and_relay_without_repository() -> Result<()> {
    let (tmp, a, b) = pair()?;
    let text = "line\n".repeat(20000);
    fs::write(a.repo.join("other"), text)?;
    let id = a.send(&b, &a.spec(&b)?)?;
    let raw = a.s.raw(&id)?;
    let (one, count) = transport::envelope(&raw, false, 0)?;
    assert_eq!(count, 1);
    assert_eq!(raw, transport::assemble(&one)?);
    let (_, count) = transport::envelope(&raw, true, 0)?;
    ensure!(count > 1);
    let mut parts = Vec::new();
    for i in (0..count).rev() {
        parts.push(transport::envelope(&raw, true, i)?.0);
    }
    assert!(transport::assemble(&parts[0]).is_err());
    assert!(transport::assemble(&format!("{}\n{}", parts[0], parts[0])).is_err());
    let mixed = parts[0].replace(&id, &uuid::Uuid::new_v4().to_string());
    assert!(transport::assemble(&format!("{}\n{}", mixed, parts[1])).is_err());
    assert!(Packet::decode(&raw[..raw.len() - 1]).is_err());
    let mut corrupt = raw.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(Packet::decode(&corrupt).is_err());
    let relay = Store::open(tmp.path())?;
    relay.set_role(Role::Relay).unwrap();
    let assembled = transport::assemble(&parts.join("\n"))?;
    relay.receive(&assembled)?;
    assert_eq!(relay.raw(&id)?, raw);
    assert!(relay.links()?.is_empty());
    assert!(relay.check(&id, false).is_err());
    let path = tmp.path().join("전달.vdibridge");
    fs::write(&path, relay.raw(&id)?)?;
    assert_eq!(crate::commands::import_file(&b.s, &path)?, id);
    let ack = b.apply(&a, &id)?;
    relay.receive(&b.s.raw(&ack)?)?;
    let receipt = transport::envelope(&relay.raw(&ack)?, false, 0)?.0;
    a.s.receive(&transport::assemble(&receipt)?)?;
    Ok(())
}
#[test]
fn files_lfs_and_submodule() -> Result<()> {
    let (_t, a, b) = pair()?;
    fs::write(a.repo.join("other"), [0, 2, 1])?;
    let mut e = a.spec(&b)?;
    e.kind = Kind::Files;
    let id = a.send(&b, &e)?;
    assert!(transport::envelope(&a.s.raw(&id)?, false, 0).is_err());
    b.apply(&a, &id)?;
    assert_eq!(fs::read(b.repo.join("other"))?, [0, 2, 1]);
    fs::write(
        a.repo.join("other"),
        "version https://git-lfs.github.com/spec/v1\n",
    )?;
    assert!(a.s.export(&e).unwrap_err().to_string().contains("LFS"));
    fs::write(a.repo.join("other"), "test")?;
    fs::write(a.repo.join(".gitattributes"), "other filter=lfs\n")?;
    assert!(a.s.export(&e).unwrap_err().to_string().contains("LFS"));
    fs::remove_file(a.repo.join(".gitattributes"))?;
    let head = g::line(&a.repo, &["rev-parse", "HEAD"])?;
    g::git(
        &a.repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head},sub"),
        ],
    )?;
    assert!(a.s.export(&e).unwrap_err().to_string().contains("서브모듈"));
    Ok(())
}
#[test]
fn conflict_and_missing_original() -> Result<()> {
    let (_t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "left\n")?;
    let id = a.send(&b, &a.spec(&b)?)?;
    fs::write(b.repo.join("other"), "right\n")?;
    g::git(&b.repo, &["add", "other"])?;
    b.commit()?;
    assert!(b.s.check(&id, false).is_err());
    b.s.check(&id, true)?;
    assert!(b.s.apply(&id, true).is_err());
    assert_eq!(b.s.status(&id)?, "conflict_files_created");
    assert!(!g::git(&b.repo, &["ls-files", "-u"])?.is_empty());
    let empty = TempDir::new()?;
    g::git(empty.path(), &["init", "--template="])?;
    assert!(g::has_originals(
        &a.s.1,
        empty.path(),
        &a.s.packet(&id)?.m,
        &a.s.packet(&id)?.body
    )
    .is_err());
    Ok(())
}
#[test]
fn mismatched_patch_never_reaches_worktree() -> Result<()> {
    let (_t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "new\n")?;
    let id = a.s.export(&a.spec(&b)?)?;
    let mut p = a.s.packet(&id)?;
    p.m.id = uuid::Uuid::new_v4().to_string();
    let broken = String::from_utf8(p.body)?.replace("-other", "-absent");
    p.m.bytes = broken.len() as u64;
    p.m.payload_sha256 = sha256(broken.as_bytes())?;
    let bad = b.s.receive(&a.s.encode(&p.m, broken.as_bytes())?)?;
    assert!(b.s.check(&bad, false).is_err());
    assert!(b.s.apply(&bad, false).is_err());
    g::clean(&b.repo)?;
    Ok(())
}

#[test]
fn binary_delete_rename_mode_roundtrip_and_signed_metadata() -> Result<()> {
    let (_t, a, b) = pair()?;
    fs::remove_file(a.repo.join("other"))?;
    fs::rename(a.repo.join("문서 a"), a.repo.join("새 파일"))?;
    fs::write(a.repo.join("binary.dat"), [0, 128, 200, 255])?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(a.repo.join("새 파일"), fs::Permissions::from_mode(0o755))?;
    }
    let mut e = a.spec(&b)?;
    e.selection.new_files = vec!["binary.dat".into(), "새 파일".into()];
    let id = a.send(&b, &e)?;
    let p = a.s.packet(&id)?;
    let mut fake = p.m.clone();
    fake.id = uuid::Uuid::new_v4().to_string();
    assert!(
        b.s.receive(&b.s.encode(&fake, &p.body)?).is_err(),
        "보낸 기기의 키로 검증해야 한다"
    );
    b.apply(&a, &id)?;
    assert!(!b.repo.join("other").exists());
    assert!(!b.repo.join("문서 a").exists());
    assert_eq!(fs::read(b.repo.join("binary.dat"))?, [0, 128, 200, 255]);
    assert_eq!(fs::read(b.repo.join("새 파일"))?, b"base\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            fs::metadata(b.repo.join("새 파일"))?.permissions().mode() & 0o111,
            0
        );
    }
    Ok(())
}
#[test]
fn resolved_range_can_start_after_common_baseline() -> Result<()> {
    let (_t, a, b) = pair()?;
    for d in [&a, &b] {
        fs::write(d.repo.join("other"), "pulled\n")?;
        g::git(&d.repo, &["add", "other"])?;
        d.commit()?;
    }
    fs::write(a.repo.join("other"), "second\n")?;
    g::git(&a.repo, &["add", "other"])?;
    a.commit()?;
    let mut e = a.spec(&b)?;
    e.range = Range::CommitRange;
    e.from = "HEAD~1".into();
    e.to = "HEAD".into();
    let id = a.send(&b, &e)?;
    b.apply(&a, &id)?;
    assert_eq!(fs::read(b.repo.join("other"))?, b"second\n");
    Ok(())
}
#[test]
fn relay_process_without_git() -> Result<()> {
    if let Some(dir) = std::env::var_os("VDIBRIDGE_RELAY_FIXTURE") {
        let dir = PathBuf::from(dir);
        assert!(g::version().is_err());
        let relay = Store::open(&dir.join("relay-data"))?;
        relay.set_role(Role::Relay).unwrap();
        let terminal = crate::commands::import_file(&relay, &dir.join("terminal.vdibridge"))?;
        let command = crate::terminal::patch_command(&relay.packet(&terminal)?, "apply", "")?;
        assert!(command.contains("VDIBRIDGE-ACK/1"));
        for name in ["patch", "receipt"] {
            let id = crate::commands::import_file(&relay, &dir.join(format!("{name}.vdibridge")))?;
            let raw = relay.raw(&id)?;
            let (text, _) = transport::envelope(&raw, false, 0)?;
            assert_eq!(transport::assemble(&text)?, raw);
            crate::commands::export_file(
                &relay,
                &id,
                &dir.join(format!("relay-{name}.vdibridge")),
            )?;
        }
        return Ok(());
    }
    let (t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "offline\n")?;
    let id = a.send(&b, &a.spec(&b)?)?;
    b.s.check(&id, false)?;
    let ack = b.s.apply(&id, false)?;
    for (s, id, name) in [(&a.s, &id, "patch"), (&b.s, &ack, "receipt")] {
        crate::commands::export_file(s, id, &t.path().join(format!("{name}.vdibridge")))?;
    }
    let terminal_peer = "c".repeat(64);
    let tree = g::head_tree(&a.repo, "HEAD", &[])?;
    a.s.connect(
        &a.repo,
        "terminal",
        &terminal_peer,
        "GitLab",
        &format!("tree:{tree}"),
        &[],
    )?;
    let mut spec = a.spec(&b)?;
    spec.project = "terminal".into();
    spec.peer = terminal_peer;
    let terminal = a.s.export(&spec)?;
    crate::commands::export_file(&a.s, &terminal, &t.path().join("terminal.vdibridge"))?;
    fs::create_dir(t.path().join("relay-data"))?;
    let out = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "integration_tests::relay_process_without_git",
            "--nocapture",
        ])
        .env("PATH", t.path().join("no-tools"))
        .env("VDIBRIDGE_RELAY_FIXTURE", t.path())
        .output()?;
    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        crate::commands::import_file(&a.s, &t.path().join("relay-receipt.vdibridge"))?,
        ack
    );
    assert_eq!(
        fs::read(t.path().join("relay-patch.vdibridge"))?,
        a.s.raw(&id)?
    );
    Ok(())
}
#[test]
fn concurrent_lock_and_uncertain_restart() -> Result<()> {
    let (_t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "new\n")?;
    let id = a.send(&b, &a.spec(&b)?)?;
    {
        let _lock = g::lock(&b.repo)?;
        assert!(b.s.check(&id, false).is_err());
    }
    b.s.check(&id, false)?;
    b.s.db()?
        .execute("UPDATE packets SET status='applying' WHERE id=?", [&id])?;
    fs::write(b.repo.join("other"), "unexpected")?;
    Store::open(&b.s.1)?.recover()?;
    assert_eq!(b.s.status(&id)?, "recovery");
    assert_eq!(fs::read(b.repo.join("other"))?, b"unexpected");
    assert!(b.s.ack(&id)?.is_none());
    Ok(())
}

#[test]
fn acknowledged_new_file_is_retained_and_push_is_separate() -> Result<()> {
    let (t, a, b) = pair()?;
    let remote = t.path().join("remote.git");
    fs::create_dir(&remote)?;
    g::git(&remote, &["init", "--bare", "--template="])?;
    g::git(
        &b.repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    )?;
    g::git(&b.repo, &["push", "-u", "origin", "HEAD"])?;
    let branch = g::branch(&b.repo)?;
    let initial = g::line(&remote, &["rev-parse", &branch])?;
    fs::write(a.repo.join("아직 미추적"), "new\n")?;
    let mut e = a.spec(&b)?;
    e.selection.new_files = vec!["아직 미추적".into()];
    let id = a.send(&b, &e)?;
    b.apply(&a, &id)?;
    e.selection.new_files.clear();
    assert!(a
        .s
        .export(&e)
        .unwrap_err()
        .to_string()
        .contains("새 변경이 없습니다"));
    assert!(!b.s.git_action(&id, "review", "")?.is_empty());
    b.s.git_action(&id, "commit", "수신 변경 검토")?;
    assert_eq!(g::line(&remote, &["rev-parse", &branch])?, initial);
    b.s.git_action(&id, "push", "")?;
    assert_eq!(
        g::line(&remote, &["rev-parse", &branch])?,
        g::line(&b.repo, &["rev-parse", "HEAD"])?
    );
    Ok(())
}
#[test]
fn cancelled_jobs_and_complete_chunk_delivery() -> Result<()> {
    use std::sync::{atomic::AtomicBool, Arc};
    g::job(Arc::new(AtomicBool::new(true)), || {
        assert!(sha256(b"test").is_err());
        assert!(g::version().is_err())
    });
    let (_t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "line\n".repeat(24000))?;
    let id = a.s.export(&a.spec(&b)?)?;
    let (text, n) = transport::envelope(&a.s.raw(&id)?, true, 0)?;
    assert!(n > 1);
    let mut damaged: serde_json::Value =
        serde_json::from_str(text.strip_prefix("VDIBRIDGE/1 ").unwrap())?;
    damaged["chunk_sha256"] = serde_json::Value::String("0".repeat(64));
    assert!(transport::assemble(&format!("VDIBRIDGE/1 {damaged}"))
        .unwrap_err()
        .to_string()
        .contains("해시"));
    a.s.copied(&id, 0, n)?;
    a.s.copied(&id, 0, n)?;
    assert_eq!(a.s.status(&id)?, "exported");
    for i in 1..n {
        a.s.copied(&id, i, n)?;
    }
    assert_eq!(a.s.status(&id)?, "waiting");
    Ok(())
}

#[test]
fn network_patch_receipt_and_offline_relay() -> Result<()> {
    use std::sync::Arc;
    use transport::network::Network;
    for relay_mode in [false, true] {
        let (t, a, b) = pair()?;
        let dir = t.path().join("relay");
        fs::create_dir(&dir)?;
        let relay = Store::open(&dir)?;
        relay.set_role(Role::Relay).unwrap();
        let na = Network::new(a.s.clone(), Arc::new(|_| {}))?;
        let nb = Network::new(
            if relay_mode {
                relay.clone()
            } else {
                b.s.clone()
            },
            Arc::new(|_| {}),
        )?;
        let aa = na.start("127.0.0.1:0")?;
        let ba = nb.start("127.0.0.1:0")?;
        let target = nb.store.device()?;
        na.pair(&ba, &target, &transport::tls::fingerprint(&target)?)?;
        nb.pair(
            &aa,
            &a.s.device()?,
            &transport::tls::fingerprint(&a.s.device()?)?,
        )?;
        fs::write(a.repo.join("other"), "network\n")?;
        let e = a.spec(&b)?;
        let id = a.s.export(&e)?;
        if !relay_mode {
            b.s.db()?
                .execute("UPDATE links SET project='unrelated'", [])?;
            assert!(na.packet(&target, &id).is_err());
            assert!(b.s.raw(&id).is_err());
            b.s.db()?.execute("UPDATE links SET project='demo'", [])?;
        }
        na.packet(&target, &id)?;
        if relay_mode {
            let clip = transport::envelope(&relay.raw(&id)?, true, 0)?.0;
            b.s.receive(&transport::assemble(&clip)?)?;
        }
        b.s.check(&id, false)?;
        let ack = b.s.apply(&id, false)?;
        if relay_mode {
            relay.receive(&transport::assemble(
                &transport::envelope(&b.s.raw(&ack)?, false, 0)?.0,
            )?)?;
        }
        nb.packet(&a.s.device()?, &ack)?;
        assert_eq!(a.s.status(&id)?, "synced");
        na.stop();
        nb.stop();
    }
    Ok(())
}
#[test]
fn retention_preserves_active_baseline_and_pending_packet() -> Result<()> {
    let (_t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "pending")?;
    let id = a.s.export(&a.spec(&b)?)?;
    let baseline = a.s.link("demo", &b.s.device()?)?.baseline;
    let inbox = a.s.1.join("inbox");
    fs::create_dir_all(&inbox)?;
    let stale = inbox.join("stale");
    fs::File::create(&stale)?.set_len(2 << 20)?;
    crate::transport::network::Network::new(a.s.clone(), std::sync::Arc::new(|_| {}))?;
    crate::retention::settings(&a.s, 1, 1 << 20)?;
    crate::retention::cleanup(&a.s)?;
    assert!(!stale.exists());
    let s = g::load_snapshot(&a.s.1, &baseline)?;
    for b in s.values() {
        assert!(a.s.1.join("blobs").join(&b.sha256).is_file());
    }
    assert!(a.s.raw(&id).is_ok());
    Ok(())
}

#[test]
fn gitless_relay_socket_clipboard_roundtrip() -> Result<()> {
    use crate::transport::{network::Network, tls::fingerprint};
    use std::{
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    fn await_ready(mut check: impl FnMut() -> bool) -> Result<()> {
        let t = Instant::now();
        while !check() {
            ensure!(
                t.elapsed() < Duration::from_secs(25),
                "중계 기기 응답 시간 초과"
            );
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
    if let Some(dir) = std::env::var_os("VDIBRIDGE_NET_RELAY_TEST") {
        let dir = PathBuf::from(dir);
        assert!(g::version().is_err());
        let relay = Store::open(&dir.join("relay"))?;
        relay.set_role(Role::Relay).unwrap();
        let n = Network::new(relay.clone(), Arc::new(|_| {}))?;
        let addr = n.start("127.0.0.1:0")?;
        let peer = std::env::var("VDIBRIDGE_TEST_PEER")?;
        n.pair(
            &std::env::var("VDIBRIDGE_TEST_ADDRESS")?,
            &peer,
            &fingerprint(&peer)?,
        )?;
        g::immutable(&dir.join("relay-address"), addr.as_bytes())?;
        let id = std::env::var("VDIBRIDGE_TEST_PACKAGE")?;
        await_ready(|| relay.status(&id).is_ok())?;
        let raw = relay.raw(&id)?;
        let (_, count) = transport::envelope(&raw, true, 0)?;
        assert!(count > 1);
        let chunks = (0..count)
            .map(|i| transport::envelope(&raw, true, i).map(|c| c.0))
            .collect::<Result<Vec<_>>>()?;
        g::immutable(&dir.join("to-vdi"), chunks.join("\n").as_bytes())?;
        await_ready(|| dir.join("from-vdi").is_file())?;
        let ack = relay.receive(&transport::assemble(&fs::read_to_string(
            dir.join("from-vdi"),
        )?)?)?;
        n.packet(&peer, &ack)?;
        n.stop();
        return Ok(());
    }
    let (t, a, b) = pair()?;
    fs::write(
        a.repo.join("other"),
        "network with offline relay\n".repeat(4000),
    )?;
    let id = a.s.export(&a.spec(&b)?)?;
    fs::create_dir(t.path().join("relay"))?;
    let relay = Store::open(&t.path().join("relay"))?.device()?;
    let na = Network::new(a.s.clone(), Arc::new(|_| {}))?;
    let addr = na.start("127.0.0.1:0")?;
    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "integration_tests::gitless_relay_socket_clipboard_roundtrip",
        ])
        .env("PATH", t.path().join("no-tools"))
        .env("VDIBRIDGE_NET_RELAY_TEST", t.path())
        .env("VDIBRIDGE_TEST_PACKAGE", &id)
        .env("VDIBRIDGE_TEST_PEER", a.s.device()?)
        .env("VDIBRIDGE_TEST_ADDRESS", addr)
        .spawn()?;
    let result = (|| -> Result<()> {
        await_ready(|| t.path().join("relay-address").is_file())?;
        na.pair(
            &fs::read_to_string(t.path().join("relay-address"))?,
            &relay,
            &fingerprint(&relay)?,
        )?;
        na.packet(&relay, &id)?;
        await_ready(|| t.path().join("to-vdi").is_file())?;
        b.s.receive(&transport::assemble(&fs::read_to_string(
            t.path().join("to-vdi"),
        )?)?)?;
        b.s.check(&id, false)?;
        let ack = b.s.apply(&id, false)?;
        let text = transport::envelope(&b.s.raw(&ack)?, false, 0)?.0;
        g::immutable(&t.path().join("from-vdi"), text.as_bytes())?;
        await_ready(|| a.s.status(&id).is_ok_and(|s| s == "synced"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let exit = child.wait()?;
    na.stop();
    result?;
    ensure!(exit.success(), "중계 프로세스가 실패했습니다.");
    Ok(())
}

#[test]
fn retention_expires_packets_history_and_inbox_by_age() -> Result<()> {
    use std::time::{Duration, SystemTime};
    let (t, a, b) = pair()?;
    fs::write(a.repo.join("other"), "archived")?;
    let id = a.s.export(&a.spec(&b)?)?;
    let dir = t.path().join("archive");
    fs::create_dir(&dir)?;
    let relay = Store::open(&dir)?;
    relay.set_role(Role::Relay).unwrap();
    let _network = transport::network::Network::new(relay.clone(), std::sync::Arc::new(|_| {}))?;
    relay.receive(&a.s.raw(&id)?)?;
    let inbox = relay.1.join("inbox/stale");
    fs::write(&inbox, "old")?;
    for p in [&inbox, &relay.raw_path(&id)?, &relay.patch_path(&id)?] {
        fs::File::options()
            .write(true)
            .open(p)?
            .set_modified(SystemTime::now() - Duration::from_secs(3 * 86400))?;
    }
    relay
        .db()?
        .execute("UPDATE history_time SET created=0", [])?;
    crate::retention::settings(&relay, 1, 4 << 20)?;
    assert!(
        crate::retention::cleanup(&relay)?["freed"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(relay.status(&id)?, "archived");
    assert!(relay.list(true, 0)?.is_empty());
    assert!(!inbox.exists());
    assert!(relay.receive(&a.s.raw(&id)?).is_err());
    assert!(!relay.raw_path(&id)?.exists());
    Ok(())
}

#[test]
fn terminal_round_trip_and_manual_approval() -> Result<()> {
    use crate::terminal as t;
    use base64::{engine::general_purpose::STANDARD, Engine};
    let temp = TempDir::new()?;
    let mac = Device::new(temp.path(), "mac")?;
    let vdi = Device::new(temp.path(), "vdi")?;
    fs::create_dir(temp.path().join("host"))?;
    let host = Store::open(&temp.path().join("host"))?;
    host.set_role(Role::Relay).unwrap();
    let mut spec = mac.spec(&vdi)?;
    let omit = vec!["other".to_string()];
    let line = t::connection(&mac.s, &mac.repo, &omit, "demo", false)?;
    let contact = t::contact(&line)?;
    assert_eq!(contact.device, mac.s.device()?);
    assert!(t::contact("VDIBRIDGE-LINK/1 {}").is_err());
    let start = g::head_tree(&vdi.repo, "HEAD", &omit)?;
    mac.s.connect(
        &mac.repo,
        "demo",
        &spec.peer,
        "GitLab",
        &format!("tree:{start}"),
        &omit,
    )?;
    assert!(mac.s.link("demo", &spec.peer)?.terminal);
    fs::write(mac.repo.join("문서 a"), "forward\n")?;
    let id = mac.s.export(&spec)?;
    host.receive(&mac.s.raw(&id)?)?;
    let p = host.packet(&id)?;
    let script = t::patch_command(&p, "apply", "")?;
    for token in [
        "FromBase64String",
        "Get-BridgeFileHash $patch",
        "$LASTEXITCODE -ne 0",
        "apply --check --index --binary",
        "apply --index --binary",
        "write-tree",
        "VDIBRIDGE-ACK/1",
    ] {
        assert!(script.contains(token), "{token}");
    }
    for token in [" commit ", " push ", "git am"] {
        assert!(!script.contains(token));
    }
    let trees = p.m.terminal.as_ref().unwrap();
    let ack = |hash: &str, tree: &str| {
        format!(
            "{}{}",
            t::ACK,
            serde_json::json!({"package_id":id,"manifest_sha256":hash,"target_tree":tree})
        )
    };
    let before = mac.s.link("demo", &spec.peer)?.baseline;
    assert!(t::ack(&mac.s, &ack("bad", &trees.target), true).is_err());
    assert!(t::ack(&mac.s, &ack(&p.manifest_hash, &trees.base), true).is_err());
    let valid = ack(&p.manifest_hash, &trees.target);
    t::ack(&mac.s, &valid, false)?;
    assert_eq!(mac.s.link("demo", &spec.peer)?.baseline, before);
    t::ack(&mac.s, &valid, true)?;
    t::ack(&mac.s, &valid, true)?;
    assert_eq!(mac.s.link("demo", &spec.peer)?.epoch, 1);
    assert_eq!(mac.s.status(&id)?, "synced");
    g::git(&mac.repo, &["add", "-u"])?;
    mac.commit()?;
    fs::write(vdi.repo.join("문서 a"), "forward\n")?;
    g::git(&vdi.repo, &["add", "-u"])?;
    vdi.commit()?;
    fs::write(vdi.repo.join("문서 a"), "reverse\n")?;
    spec.selection.exclude = omit;
    let base = g::at(&vdi.s.1, &vdi.repo, "HEAD", &spec.selection)?;
    let target = g::working(&vdi.s.1, &vdi.repo, &spec.selection)?;
    let patch = g::patch(&vdi.s.1, &vdi.repo, &base, &target)?;
    let mut envelope = serde_json::json!({"range":"since_sync","project":"demo","peer":spec.peer,"recipient":mac.s.device()?,"epoch":1,"anchor":trees.target,"base_tree":trees.target,"target_tree":g::snapshot_tree(&vdi.s.1,&vdi.repo,&target)?,"sha256":"bad","patch":STANDARD.encode(&patch)});
    assert!(t::receive(&mac.s, &format!("{}{envelope}", t::PATCH)).is_err());
    envelope["sha256"] = serde_json::json!(sha256(&patch)?);
    let rid = t::receive(&mac.s, &format!("{}{envelope}", t::PATCH))?;
    assert_eq!(mac.s.packet(&rid)?.body, patch);
    mac.s.check(&rid, false)?;
    mac.s.apply(&rid, false)?;
    assert_eq!(fs::read(mac.repo.join("문서 a"))?, b"reverse\n");
    assert_eq!(mac.s.link("demo", &spec.peer)?.epoch, 2);
    assert!(mac
        .s
        .export(&spec)
        .unwrap_err()
        .to_string()
        .contains("새 변경"));
    Ok(())
}

#[test]
fn terminal_scripts_execute_with_git() -> Result<()> {
    use crate::terminal as t;
    let shell = if cfg!(windows) {
        "powershell.exe"
    } else {
        "pwsh"
    };
    if Command::new(shell).arg("-Version").output().is_err() {
        eprintln!("PowerShell이 설치된 실행 환경에서 검증합니다.");
        return Ok(());
    }
    let temp = TempDir::new()?;
    let mac = Device::new(temp.path(), "mac")?;
    let vdi = Device::new(temp.path(), "vdi")?;
    for d in [&mac, &vdi] {
        g::git(&d.repo, &["mv", "문서 a", "retry-policy.ini"])?;
        fs::write(d.repo.join("retry-policy.ini"), "max_attempts = 3\n")?;
        g::git(&d.repo, &["add", "-u"])?;
        d.commit()?;
    }
    let script_file = temp.path().join("test.ps1");
    let execute = |script: &str| -> Result<String> {
        fs::write(
            &script_file,
            format!("\u{feff}function Set-Clipboard {{ param($Value,$ErrorAction) }}\n{script}"),
        )?;
        let out = Command::new(shell)
            .current_dir(&vdi.repo)
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(&script_file)
            .output()?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    };
    let omit = vec!["other".to_owned()];
    let start = t::connection(&mac.s, &mac.repo, &omit, "payments-api", true)?;
    let output = execute(&start)?;
    assert!(output.contains("SYNCED"));
    let c = t::contact(output.lines().last().unwrap())?;
    mac.s.connect(
        &mac.repo,
        "payments-api",
        &c.device,
        "GitLab",
        &format!("tree:{}", c.tree),
        &omit,
    )?;
    let mut spec = mac.spec(&vdi)?;
    spec.peer = c.device;
    spec.project = "payments-api".into();
    fs::write(mac.repo.join("retry-policy.ini"), "max_attempts = 4\n")?;
    let id = mac.s.export(&spec)?;
    let p = mac.s.packet(&id)?;
    let ack = execute(&t::patch_command(&p, "apply", "")?)?;
    t::ack(&mac.s, &ack, true)?;
    assert_eq!(
        fs::read(vdi.repo.join("retry-policy.ini"))?,
        b"max_attempts = 4\n"
    );
    execute(&t::patch_command(&p, "review", "")?)?;
    execute(&t::patch_command(&p, "commit", "회신 ' 검토")?)?;
    g::git(&mac.repo, &["add", "-u"])?;
    mac.commit()?;
    let status = t::status_command(&mac.s, "payments-api", &spec.peer)?;
    assert!(execute(&status)?.contains("SYNCED"));
    let colleague = temp.path().join("colleague");
    g::git(
        temp.path(),
        &["clone", "-q", "--", vdi.repo.to_str().unwrap(), "colleague"],
    )?;
    g::git(&colleague, &["config", "user.name", "team"])?;
    g::git(
        &colleague,
        &["config", "user.email", "team@example.invalid"],
    )?;
    g::git(&colleague, &["config", "commit.gpgSign", "false"])?;
    for attempts in [5, 6] {
        fs::write(
            colleague.join("retry-policy.ini"),
            format!("max_attempts = {attempts}\n"),
        )?;
        g::git(&colleague, &["commit", "-qam", "재시도 횟수 수정"])?;
    }
    g::git(
        &vdi.repo,
        &["pull", "--ff-only", colleague.to_str().unwrap(), "HEAD"],
    )?;
    let drift = execute(&status)?;
    assert!(drift.contains("DRIFTED") && drift.contains("retry-policy.ini"));
    let previous = g::line(&vdi.repo, &["write-tree"])?;
    let reverse = t::export_command(
        &mac.s,
        "payments-api",
        &spec.peer,
        Range::SinceSync,
        "",
        "HEAD",
    )?;
    let returned = t::receive(&mac.s, &execute(&reverse)?)?;
    assert_eq!(g::line(&vdi.repo, &["write-tree"])?, previous);
    mac.s.check(&returned, false)?;
    mac.s.apply(&returned, false)?;
    assert_eq!(
        fs::read(mac.repo.join("retry-policy.ini"))?,
        b"max_attempts = 6\n"
    );
    assert_eq!(mac.s.apply(&returned, false)?, returned);
    mac.s
        .command(&returned, Shell::Zsh, Action::Commit, "VDI 변경 검토")?;
    mac.s.git_action(&returned, "commit", "VDI 변경 검토")?;
    assert!(g::clean(&mac.repo).is_ok());
    let inspect = |range: Range, from: &str, to: &str| -> Result<serde_json::Value> {
        let cmd = t::export_command(&mac.s, "payments-api", &spec.peer, range, from, to)?;
        let text = execute(&cmd)?;
        Ok(serde_json::from_str(text.strip_prefix(t::PATCH).unwrap())?)
    };
    use base64::{engine::general_purpose::STANDARD, Engine};
    let last = inspect(Range::CommitRange, "HEAD~2", "HEAD")?;
    assert!(
        String::from_utf8(STANDARD.decode(last["patch"].as_str().unwrap())?)?
            .contains("-max_attempts = 4")
    );
    fs::write(vdi.repo.join("retry-policy.ini"), "max_attempts = 7\n")?;
    g::git(&vdi.repo, &["add", "-u"])?;
    let staged_tree = g::line(&vdi.repo, &["write-tree"])?;
    fs::write(vdi.repo.join("retry-policy.ini"), "max_attempts = 8\n")?;
    let dirty = execute(&t::status_command(&mac.s, "payments-api", &spec.peer)?)?;
    assert!(dirty.contains("SYNCED") && dirty.contains("커밋하지 않은"));
    for (range, expected) in [(Range::Staged, "7"), (Range::WorkingTree, "8")] {
        let packet = inspect(range, "", "HEAD")?;
        let body = String::from_utf8(STANDARD.decode(packet["patch"].as_str().unwrap())?)?;
        assert!(body.contains(&format!("+max_attempts = {expected}")));
    }
    assert_eq!(g::line(&vdi.repo, &["write-tree"])?, staged_tree);
    assert!(execute(&t::patch_command(&p, "apply", "")?).is_err());
    mac.s
        .db()?
        .execute("UPDATE terminal_links SET tree=?", ["f".repeat(40)])?;
    let missing = t::export_command(
        &mac.s,
        "payments-api",
        &spec.peer,
        Range::SinceSync,
        "",
        "HEAD",
    )?;
    assert!(execute(&missing).is_err());
    Ok(())
}

#[test]
fn unsigned_ack_cannot_advance_an_app_link() -> Result<()> {
    let (_tmp, a, b) = pair()?;
    fs::write(a.repo.join("문서 a"), "local\n")?;
    let id = a.s.export(&a.spec(&b)?)?;
    let p = a.s.packet(&id)?;
    let text = format!(
        "{}{}",
        crate::terminal::ACK,
        serde_json::json!({"package_id":id,"manifest_sha256":p.manifest_hash,"target_tree":g::snapshot_tree(&a.s.1,&a.repo,&g::load_snapshot(&a.s.1,&p.m.target)?)?})
    );
    assert!(crate::terminal::ack(&a.s, &text, true).is_err());
    assert_eq!(a.s.link("demo", &b.s.device()?)?.epoch, 0);
    Ok(())
}
#[test]
fn mismatched_contact_tree_preserves_index_and_connection() -> Result<()> {
    let tmp = TempDir::new()?;
    let d = Device::new(tmp.path(), "mac")?;
    fs::write(d.repo.join("other"), "keep staged\n")?;
    g::git(&d.repo, &["add", "--", "other"])?;
    let staged = g::line(&d.repo, &["write-tree"])?;
    let omit = vec!["other".to_owned()];
    let text = crate::terminal::connection(&d.s, &d.repo, &omit, "한 글 = / demo", false)?;
    assert_eq!(text.lines().count(), 1);
    let c = crate::terminal::contact(&text)?;
    assert_eq!(c.project, "한 글 = / demo");
    assert_ne!(c.tree, g::line(&d.repo, &["rev-parse", "HEAD^{tree}"])?);
    assert!(d
        .s
        .connect(&d.repo, &c.project, &"f".repeat(64), "", "tree:bad", &omit)
        .is_err());
    assert!(d.s.links()?.is_empty());
    assert_eq!(g::line(&d.repo, &["write-tree"])?, staged);
    Ok(())
}

#[test]
fn project_profiles_survive_migration_and_restart() -> Result<()> {
    let (_tmp, a, b) = pair()?;
    let peer = b.s.device()?;
    let baseline = a.s.link("demo", &peer)?.baseline;
    let path = a.s.1.clone();
    // 오래된 DB에는 링크와 전역 전달 방식만 있다.
    a.s.db()?.execute_batch(
        "DROP TABLE project_profiles; UPDATE preferences SET value='file' WHERE name='mode';",
    )?;
    drop(a.s);
    let s = Store::open(&path)?;
    assert_eq!(
        s.link("demo", &peer)?.settings.delivery_mode,
        DeliveryMode::File
    );
    s.connect_project(
        &a.repo,
        ("other", &peer),
        "GitLab",
        &baseline,
        &[],
        InitialSettings {
            target_env: Some(TargetEnv::App),
            delivery_mode: Some(DeliveryMode::Clipboard),
            relay_peer: None,
        },
    )?;
    let first = ProjectSettings {
        target_env: TargetEnv::VdiTerminal,
        delivery_mode: DeliveryMode::Private,
        relay_peer: Some(peer.clone()),
    };
    s.project_settings("demo", &peer, &first)?;
    let bad = ProjectSettings {
        relay_peer: Some("invalid".into()),
        ..first.clone()
    };
    assert!(s.project_settings("demo", &peer, &bad).is_err());
    assert!(s.project_settings("missing", &peer, &first).is_err());
    drop(s);
    let s = Store::open(&path)?;
    assert_eq!(s.link("demo", &peer)?.settings, first);
    assert_eq!(
        s.link("other", &peer)?.settings,
        ProjectSettings {
            target_env: TargetEnv::App,
            delivery_mode: DeliveryMode::Clipboard,
            relay_peer: None
        }
    );
    Ok(())
}

#[test]
fn discovery_filters_interfaces_and_keeps_tailnet_suggestions_separate() -> Result<()> {
    use transport::discovery;
    let ips = [
        "8.8.8.8",
        "0.0.0.0",
        "::",
        "100.63.255.255",
        "100.128.0.0",
        "172.32.0.1",
        "100.64.0.0",
        "100.127.255.255",
        "10.0.0.2",
        "192.168.1.2",
        "172.31.1.2",
        "127.0.0.1",
    ];
    let status = serde_json::json!({"BackendState":"Running","Self":{"DNSName":"mac.demo.ts.net."},"Peer":{"p":{"HostName":"pc","DNSName":"pc.demo.ts.net.","Online":false},"bad":{"DNSName":"example.com.","TailscaleIPs":["8.8.8.8"]}}});
    let data = serde_json::to_value(discovery::discover(
        ips.iter().map(|s| s.parse().unwrap()),
        &status,
        None,
    ))?;
    let addresses: Vec<_> = data["listen_candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["address"].as_str().unwrap())
        .collect();
    assert_eq!(
        addresses,
        [
            "10.0.0.2:47321",
            "100.127.255.255:47321",
            "100.64.0.0:47321",
            "127.0.0.1:47321",
            "172.31.1.2:47321",
            "192.168.1.2:47321",
            "mac.demo.ts.net:47321"
        ]
    );
    assert_eq!(
        data["tailscale_peers"],
        serde_json::json!([{"name":"pc","address":"pc.demo.ts.net:47321","online":false}])
    );
    assert!(data["pair_invite"].is_null());
    Ok(())
}
