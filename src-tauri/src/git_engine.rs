use crate::{
    models::*,
    package::{self, sha256, valid_path, MAX_PACKAGE_BYTES},
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs::{self, File},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tempfile::{NamedTempFile, TempDir};

thread_local! {static CANCEL:RefCell<Option<(Arc<AtomicBool>,Instant)>>=const {RefCell::new(None)};}
pub fn job<T>(flag: Arc<AtomicBool>, f: impl FnOnce() -> T) -> T {
    CANCEL.with(|c| c.replace(Some((flag, Instant::now()))));
    let result = f();
    CANCEL.with(|c| c.replace(None));
    result
}
pub fn running() -> Result<()> {
    ensure!(
        !CANCEL.with(|c| c
            .borrow()
            .as_ref()
            .is_some_and(|(flag, start)| flag.load(Ordering::Relaxed)
                || start.elapsed() > Duration::from_secs(600))),
        "작업을 취소했거나 제한 시간 10분을 넘었습니다."
    );
    Ok(())
}
fn output(file: &mut File) -> Result<Vec<u8>> {
    file.rewind()?;
    let mut b = Vec::new();
    file.take(MAX_PACKAGE_BYTES + 1).read_to_end(&mut b)?;
    ensure!(
        b.len() as u64 <= MAX_PACKAGE_BYTES,
        "Git 출력이 64 MiB를 넘습니다."
    );
    Ok(b)
}
fn run(root: &Path, args: &[&str], index: Option<&Path>, input: &[u8]) -> Result<Vec<u8>> {
    running()?;
    let mut stdin = tempfile::tempfile()?;
    stdin.write_all(input)?;
    stdin.rewind()?;
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    cmd.arg("--no-pager")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(stdin)
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?));
    if let Some(i) = index {
        cmd.env("GIT_INDEX_FILE", i);
    }
    let mut child = cmd
        .spawn()
        .context("Git을 실행할 수 없습니다. 설치 상태를 확인하세요.")?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(
                status.success(),
                "Git 작업 실패: {}",
                String::from_utf8_lossy(&output(&mut stderr)?).trim()
            );
            break;
        }
        if start.elapsed() > Duration::from_secs(120)
            || running().is_err()
            || stdout.metadata()?.len() > MAX_PACKAGE_BYTES
            || stderr.metadata()?.len() > MAX_PACKAGE_BYTES
        {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Git 작업이 취소되었거나 시간 또는 출력 상한을 넘었습니다. 저장소 상태를 확인하세요.");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    output(&mut stdout)
}
pub fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    run(root, args, None, &[])
}
pub fn line(root: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(git(root, args)?)?
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}
pub fn version() -> Result<String, String> {
    line(&std::env::temp_dir(), &["--version"]).map_err(|e| format!("{e:#}"))
}
pub fn root(path: &Path) -> Result<PathBuf> {
    Ok(dunce::canonicalize(line(
        path,
        &["rev-parse", "--show-toplevel"],
    )?)?)
}
pub fn clean(repo: &Path) -> Result<()> {
    let flags = git(repo, &["ls-files", "-v", "-z"])?;
    ensure!(
        !flags
            .split(|&b| b == 0)
            .filter_map(|p| p.first())
            .any(|c| c.is_ascii_lowercase() || *c == b'S'),
        "변경 감지를 생략한 인덱스 항목이 있습니다. 일반 체크아웃에서 검사하세요."
    );
    ensure!(
        git(
            repo,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=none"
            ]
        )?
        .is_empty(),
        "저장소에 변경 사항이 있습니다. 보존한 뒤 다시 검사하세요."
    );
    Ok(())
}
pub fn lock(repo: &Path) -> Result<File> {
    let dir = line(
        repo,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let f = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(Path::new(&dir).join("vdibridge.lock"))?;
    f.try_lock()
        .context("이 저장소에서 다른 작업이 진행 중입니다.")?;
    Ok(f)
}
pub fn immutable(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().context("저장 경로가 없습니다.")?;
    fs::create_dir_all(dir)?;
    if !path.exists() {
        let mut t = NamedTempFile::new_in(dir)?;
        t.write_all(data)?;
        t.as_file().sync_all()?;
        if let Err(e) = t.persist_noclobber(path) {
            if e.error.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(e.error.into());
            }
        }
    }
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    ensure!(
        package::bounded_file(path)? == data,
        "기존 불변 파일과 내용이 다릅니다. 저장소를 확인하세요."
    );
    Ok(())
}
pub fn project(s: &Snapshot, sel: &Selection) -> Snapshot {
    s.iter()
        .filter(|(p, _)| sel.contains(p))
        .map(|(p, b)| (p.clone(), b.clone()))
        .collect()
}
pub fn snapshot_id(s: &Snapshot) -> Result<String> {
    sha256(&serde_json::to_vec(s)?)
}
pub fn save_snapshot(dir: &Path, s: &Snapshot) -> Result<String> {
    let b = serde_json::to_vec(s)?;
    let id = sha256(&b)?;
    immutable(&dir.join("snapshots").join(&id), &b)?;
    Ok(id)
}
pub fn load_snapshot(dir: &Path, id: &str) -> Result<Snapshot> {
    ensure!(package::digest(id), "잘못된 기준 ID입니다.");
    let b = package::bounded_file(&dir.join("snapshots").join(id))?;
    ensure!(sha256(&b)? == id, "저장한 기준이 손상되었습니다.");
    Ok(serde_json::from_slice(&b)?)
}
fn items(data: &[u8]) -> Result<Vec<(&str, &str)>> {
    data.split(|b| *b == 0)
        .filter(|b| !b.is_empty())
        .map(|b| {
            std::str::from_utf8(b)?
                .split_once('\t')
                .context("Git 경로를 읽을 수 없습니다.")
        })
        .collect()
}
#[derive(Clone, Copy)]
enum Source<'a> {
    Tree(&'a str),
    Index,
    Working,
}
fn check_attr(repo: &Path, path: &str, source: Source<'_>) -> Result<()> {
    let option = match source {
        Source::Tree(id) => Some(format!("--source={id}")),
        Source::Index => Some("--cached".to_owned()),
        Source::Working => None,
    };
    let mut a = vec!["check-attr", "-z"];
    if let Some(s) = &option {
        a.push(s)
    }
    a.extend(["filter", "--", path]);
    let b = git(repo, &a)?;
    ensure!(
        !b.ends_with(b"\0lfs\0"),
        "Git LFS 파일은 지원하지 않습니다. 제외하세요: {path}"
    );
    Ok(())
}
fn read_entries(
    dir: &Path,
    repo: &Path,
    data: &[u8],
    sel: &Selection,
    source: Source<'_>,
) -> Result<Snapshot> {
    let mut result = Snapshot::new();
    let mut folded = BTreeSet::new();
    for (meta, p) in items(data)? {
        if !sel.contains(p) {
            continue;
        }
        ensure!(
            valid_path(p) && folded.insert(package::path_key(p)),
            "지원하지 않거나 중복된 경로입니다: {p}"
        );
        let v: Vec<_> = meta.split_whitespace().collect();
        ensure!(v.len() == 3, "Git 항목 형식을 확인하세요.");
        let mode = u32::from_str_radix(v[0], 8)?;
        ensure!(
            mode != 0o160000,
            "서브모듈은 지원하지 않습니다. 제외하세요: {p}"
        );
        ensure!(
            matches!(mode, 0o100644 | 0o100755),
            "링크 또는 특수 파일을 제외하세요: {p}"
        );
        let oid = if matches!(source, Source::Tree(_)) {
            v[2]
        } else {
            ensure!(v[2] == "0", "충돌을 해결하세요: {p}");
            v[1]
        };
        check_attr(repo, p, source)?;
        let size = line(repo, &["cat-file", "-s", oid])?.parse::<u64>()?;
        ensure!(size <= MAX_PACKAGE_BYTES, "파일이 64 MiB를 넘습니다: {p}");
        let b = git(repo, &["cat-file", "blob", oid])?;
        ensure!(
            !b.starts_with(b"version https://git-lfs.github.com/spec/v1"),
            "Git LFS 포인터를 제외하세요: {p}"
        );
        let hash = sha256(&b)?;
        immutable(&dir.join("blobs").join(&hash), &b)?;
        result.insert(
            p.to_owned(),
            Blob {
                sha256: hash,
                bytes: size,
                mode,
            },
        );
    }
    Ok(result)
}
pub fn commit(repo: &Path, rev: &str) -> Result<String> {
    ensure!(
        !rev.is_empty()
            && rev.len() <= 256
            && rev
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._/-~^".contains(&b))
            && !rev.starts_with('-'),
        "커밋 이름을 확인하세요."
    );
    line(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{rev}^{{commit}}"),
        ],
    )
}
pub fn at(dir: &Path, repo: &Path, rev: &str, sel: &Selection) -> Result<Snapshot> {
    if rev == "HEAD" && git(repo, &["rev-parse", "--verify", "HEAD"]).is_err() {
        let branch = line(repo, &["symbolic-ref", "HEAD"])?;
        ensure!(
            git(repo, &["show-ref", "--verify", &branch]).is_err(),
            "HEAD를 확인하세요."
        );
        return Ok(Snapshot::new());
    }
    let id = commit(repo, rev)?;
    read_entries(
        dir,
        repo,
        &git(repo, &["ls-tree", "-rz", &id])?,
        sel,
        Source::Tree(&id),
    )
}
pub fn staged(dir: &Path, repo: &Path, sel: &Selection) -> Result<Snapshot> {
    read_entries(
        dir,
        repo,
        &git(repo, &["ls-files", "--stage", "-z"])?,
        sel,
        Source::Index,
    )
}
pub fn working(dir: &Path, repo: &Path, sel: &Selection) -> Result<Snapshot> {
    let temp = TempDir::new()?;
    let index = temp.path().join("index");
    // 파일 통계 캐시를 복사하지 않아 검증 때 작업 파일의 바이트를 다시 읽는다.
    let data = git(repo, &["ls-files", "--stage", "-z"])?;
    run(
        repo,
        &["update-index", "-z", "--index-info"],
        Some(&index),
        &data,
    )?;
    let flags = git(repo, &["ls-files", "-t", "-z"])?;
    for path in std::str::from_utf8(&flags)?
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("S "))
    {
        ensure!(
            !sel.contains(path),
            "체크아웃에서 생략한 경로를 제외하세요: {path}"
        );
    }
    let mut paths = BTreeSet::new();
    for (meta, p) in items(&data)? {
        if sel.contains(p) {
            ensure!(!meta.starts_with("160000"), "서브모듈을 제외하세요: {p}");
            ensure!(
                meta.ends_with(" 0"),
                "충돌을 해결하거나 해당 경로를 제외하세요: {p}"
            );
            paths.insert(p.to_owned());
        }
    }
    paths.extend(sel.new_files.iter().filter(|p| sel.contains(p)).cloned());
    for p in paths {
        ensure!(valid_path(&p), "잘못된 파일 경로입니다.");
        check_attr(repo, &p, Source::Working)?;
        let path = repo.join(&p);
        if path.exists() {
            ensure!(
                dunce::canonicalize(&path)?.starts_with(repo)
                    && fs::symlink_metadata(&path)?.is_file(),
                "일반 파일을 선택하세요: {p}"
            );
            ensure!(
                path.metadata()?.len() <= MAX_PACKAGE_BYTES,
                "파일이 너무 큽니다: {p}"
            );
        }
        run(repo, &["add", "--", &p], Some(&index), &[])?;
    }
    read_entries(
        dir,
        repo,
        &run(repo, &["ls-files", "--stage", "-z"], Some(&index), &[])?,
        sel,
        Source::Working,
    )
}
pub fn changes(base: &Snapshot, target: &Snapshot) -> Vec<Change> {
    base.keys()
        .chain(target.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|k| base.get(*k) != target.get(*k))
        .map(|k| Change {
            path: k.clone(),
            before: base.get(k).cloned(),
            after: target.get(k).cloned(),
        })
        .collect()
}
fn tree(dir: &Path, repo: &Path, index: &Path, s: &Snapshot) -> Result<String> {
    run(repo, &["read-tree", "--empty"], Some(index), &[])?;
    let mut entries = Vec::new();
    for (p, v) in s {
        let b = package::bounded_file(&dir.join("blobs").join(&v.sha256))?;
        ensure!(sha256(&b)? == v.sha256, "저장된 파일 해시가 다릅니다: {p}");
        let oid = String::from_utf8(run(repo, &["hash-object", "-w", "--stdin"], None, &b)?)?;
        write!(entries, "{:o} {}\t{}\0", v.mode, oid.trim(), p)?;
    }
    run(
        repo,
        &["update-index", "-z", "--index-info"],
        Some(index),
        &entries,
    )?;
    Ok(
        String::from_utf8(run(repo, &["write-tree"], Some(index), &[])?)?
            .trim()
            .into(),
    )
}
pub fn snapshot_tree(dir: &Path, repo: &Path, s: &Snapshot) -> Result<String> {
    let t = TempDir::new()?;
    tree(dir, repo, &t.path().join("index"), s)
}
pub fn head_tree(repo: &Path, rev: &str, omit: &[String]) -> Result<String> {
    if omit.is_empty() {
        return line(repo, &["rev-parse", &format!("{rev}^{{tree}}")]);
    }
    let t = TempDir::new()?;
    let i = t.path().join("index");
    run(repo, &["read-tree", rev], Some(&i), &[])?;
    for path in omit {
        run(
            repo,
            &["update-index", "--force-remove", "--", path],
            Some(&i),
            &[],
        )?;
    }
    Ok(
        String::from_utf8(run(repo, &["write-tree"], Some(&i), &[])?)?
            .trim()
            .into(),
    )
}
fn scratch(repo: &Path) -> Result<TempDir> {
    let t = TempDir::new()?;
    let fmt = line(repo, &["rev-parse", "--show-object-format"])?;
    git(
        t.path(),
        &[
            "init",
            "-q",
            "--template=",
            &format!("--object-format={fmt}"),
        ],
    )?;
    Ok(t)
}
pub fn patch(dir: &Path, repo: &Path, base: &Snapshot, target: &Snapshot) -> Result<Vec<u8>> {
    let t = scratch(repo)?;
    let r = t.path();
    let i = r.join("temporary-index");
    let a = tree(dir, r, &i, base)?;
    let b = tree(dir, r, &i, target)?;
    git(
        r,
        &[
            "-c",
            "diff.noprefix=false",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--full-index",
            "--binary",
            "-M",
            &a,
            &b,
            "--",
        ],
    )
}
// 수신 패치를 격리된 인덱스에 먼저 적용해 manifest 밖의 변경도 찾아낸다.
pub fn validate_patch(
    dir: &Path,
    repo: &Path,
    base: &Snapshot,
    p: &package::Packet,
) -> Result<Snapshot> {
    let (target, _) = inspect_patch(dir, repo, base, &p.body, &p.m.selection)?;
    ensure!(
        snapshot_id(&target)? == p.m.target
            && serde_json::to_vec(&changes(base, &target))? == serde_json::to_vec(&p.m.files)?,
        "패치 결과가 파일 목록 또는 목표 스냅샷과 다릅니다."
    );
    Ok(target)
}
pub fn inspect_patch(
    dir: &Path,
    repo: &Path,
    base: &Snapshot,
    body: &[u8],
    selection: &Selection,
) -> Result<(Snapshot, String)> {
    let t = scratch(repo)?;
    let r = t.path();
    let i = r.join("temporary-index");
    tree(dir, r, &i, base)?;
    run(
        r,
        &["apply", "--cached", "--binary", "--whitespace=nowarn", "-"],
        Some(&i),
        body,
    )?;
    let raw = run(r, &["ls-files", "--stage", "-z"], Some(&i), &[])?;
    ensure!(
        items(&raw)?
            .iter()
            .all(|(_, path)| selection.contains(path)),
        "패치가 허용 범위 밖의 파일을 변경합니다."
    );
    let oid = String::from_utf8(run(r, &["write-tree"], Some(&i), &[])?)?;
    let oid = oid.trim();
    let target = read_entries(
        dir,
        r,
        &git(r, &["ls-tree", "-rz", oid])?,
        &Selection::default(),
        Source::Tree(oid),
    )?;
    Ok((target, oid.to_string()))
}
pub fn apply_bytes(repo: &Path, patch: &[u8], check: bool, three: bool) -> Result<()> {
    let mut args = vec!["apply", "--whitespace=nowarn", "--index"];
    if check {
        args.push("--check");
    }
    if three {
        args.push("--3way");
    }
    args.push("-");
    run(repo, &args, None, patch)?;
    Ok(())
}
pub fn has_originals(dir: &Path, repo: &Path, m: &Manifest, patch: &[u8]) -> Result<()> {
    for line in patch
        .split(|&b| b == b'\n')
        .filter_map(|line| line.strip_prefix(b"index "))
    {
        let id = std::str::from_utf8(line)?
            .split_once("..")
            .context("Git 원본 blob ID가 없습니다.")?
            .0;
        ensure!(
            matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "Git 원본 blob ID가 잘못되었습니다."
        );
        if !id.bytes().all(|b| b == b'0') {
            git(repo, &["cat-file", "-e", &format!("{id}^{{blob}}")])
                .context("3-way 패치에 기록한 원본 blob이 없습니다.")?;
        }
    }
    for b in m.files.iter().filter_map(|f| f.before.as_ref()) {
        let data = package::bounded_file(&dir.join("blobs").join(&b.sha256))?;
        let id = String::from_utf8(run(repo, &["hash-object", "--stdin"], None, &data)?)?;
        git(
            repo,
            &["cat-file", "-e", &format!("{}^{{blob}}", id.trim())],
        )
        .context("3-way 원본 blob이 없습니다. 공통 기준을 복원하세요.")?;
    }
    Ok(())
}

pub fn branch(repo: &Path) -> Result<String> {
    line(repo, &["symbolic-ref", "-q", "HEAD"])
        .or_else(|_| line(repo, &["rev-parse", "--verify", "HEAD"]))
}
pub fn commit_files(repo: &Path, m: &Manifest) -> Result<()> {
    for key in ["user.name", "user.email"] {
        let value = line(repo, &["config", "--get", key])
            .with_context(|| format!("로컬 Git 설정에서 {key}를 확인하세요."))?;
        ensure!(!value.trim().is_empty(), "Git 설정 {key}가 비어 있습니다.");
    }
    let data = git(
        repo,
        &["diff", "--cached", "--no-renames", "--name-only", "-z"],
    )?;
    ensure!(!data.is_empty(), "커밋할 변경이 없습니다.");
    let paths: BTreeSet<_> = m.files.iter().map(|f| f.path.as_str()).collect();
    ensure!(
        std::str::from_utf8(&data)?
            .split_terminator('\0')
            .all(|p| paths.contains(p)),
        "다른 파일도 스테이징되어 있습니다. 변경 사항을 따로 검토하세요."
    );
    Ok(())
}
pub fn upstream(repo: &Path) -> Result<(String, String)> {
    let branch = line(repo, &["symbolic-ref", "HEAD"])?;
    let spec = line(
        repo,
        &[
            "for-each-ref",
            "--format=%(upstream:remotename)%09%(upstream:remoteref)",
            &branch,
        ],
    )?;
    let (remote, reference) = spec
        .split_once('\t')
        .context("브랜치의 upstream을 설정하세요.")?;
    ensure!(
        !remote.is_empty()
            && remote != "."
            && !remote.starts_with('-')
            && reference.starts_with("refs/heads/"),
        "원격 추적 브랜치를 먼저 설정하세요."
    );
    Ok((remote.to_owned(), reference.to_owned()))
}
