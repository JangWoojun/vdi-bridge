use crate::package::{digest, path_key, valid_path};
use anyhow::{bail, ensure, Context, Result};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
};
pub const CHUNK: usize = 128 << 10;
pub const LIMIT: u64 = 32 << 30;
pub const COUNT: usize = 4096;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub hash: Option<String>,
}
pub type Sources = BTreeMap<String, PathBuf>;
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Skip,
    Rename,
    Overwrite,
}
pub(super) fn safe_type(dir: &Dir, name: &str) -> Result<cap_std::fs::Metadata> {
    let m = dir.symlink_metadata(name)?;
    #[cfg(windows)]
    {
        use cap_std::fs::MetadataExt;
        ensure!(
            m.file_attributes() & 0x400 == 0,
            "재분석 지점은 열 수 없습니다."
        );
    }
    ensure!(
        m.is_dir() || m.is_file(),
        "링크와 특수 파일은 전송할 수 없습니다."
    );
    Ok(m)
}
pub fn root(path: &Path) -> Result<Dir> {
    ensure!(path.is_absolute(), "로컬 절대 경로가 필요합니다.");
    let mut base = PathBuf::new();
    let mut dir = None;
    for c in path.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => base.push(c.as_os_str()),
            Component::Normal(v) => {
                if dir.is_none() {
                    dir = Some(Dir::open_ambient_dir(&base, cap_std::ambient_authority())?);
                }
                let d = dir.as_ref().unwrap();
                let n = v.to_str().context("경로 인코딩을 확인하세요.")?;
                ensure!(safe_type(d, n)?.is_dir(), "폴더를 열 수 없습니다.");
                dir = Some(d.open_dir_nofollow(n)?);
            }
            _ => bail!("상위 경로는 허용되지 않습니다."),
        }
    }
    match dir {
        Some(dir) => Ok(dir),
        None => Ok(Dir::open_ambient_dir(base, cap_std::ambient_authority())?),
    }
}
fn segment(dir: &Dir, name: &str, create: bool) -> Result<Dir> {
    if create {
        alias_check(dir, name)?;
        match dir.create_dir(name) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    ensure!(
        safe_type(dir, name)?.is_dir(),
        "대상 폴더에 이름 충돌이 있습니다."
    );
    Ok(dir.open_dir_nofollow(name)?)
}
fn alias_check(dir: &Dir, name: &str) -> Result<()> {
    let key = path_key(name);
    for e in dir.entries()? {
        let name2 = e?.file_name();
        let name2 = name2.to_string_lossy();
        ensure!(
            name2 == name || path_key(&name2) != key,
            "대소문자나 유니코드 표기가 겹치는 파일이 있습니다."
        );
    }
    Ok(())
}
pub fn parent(dir: &Dir, path: &str, create: bool) -> Result<(Dir, String)> {
    ensure!(valid_path(path), "안전하지 않은 상대 경로입니다.");
    let mut d = dir.try_clone()?;
    let mut parts = path.split('/').peekable();
    while let Some(n) = parts.next() {
        if parts.peek().is_none() {
            return Ok((d, n.to_owned()));
        }
        d = segment(&d, n, create)?;
    }
    bail!("파일명이 없습니다.")
}
pub fn regular(dir: &Dir, n: &str) -> Result<File> {
    ensure!(safe_type(dir, n)?.is_file(), "일반 파일만 열 수 있습니다.");
    let f = dir
        .open_with(n, OpenOptions::new().read(true).follow(FollowSymlinks::No))?
        .into_std();
    ensure!(f.metadata()?.is_file(), "일반 파일만 열 수 있습니다.");
    Ok(f)
}
pub fn source(s: &Sources, path: &str) -> Result<(Dir, String)> {
    ensure!(valid_path(path), "전송 경로를 확인하세요.");
    let top = path.split('/').next().unwrap();
    let base = s.get(top).context("선택한 항목 바깥 경로입니다.")?;
    parent(&root(base)?, path, false)
}
pub fn selected(paths: &[PathBuf], private: &Path) -> Result<Sources> {
    ensure!(
        !paths.is_empty() && paths.len() <= COUNT,
        "선택할 수 있는 항목은 1~4096개입니다."
    );
    let mut s = Sources::new();
    for p in paths {
        let meta = std::fs::symlink_metadata(p)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "재분석 지점은 선택할 수 없습니다."
            );
        }
        ensure!(!meta.is_symlink(), "링크는 선택할 수 없습니다.");
        let p = dunce::canonicalize(p)?;
        ensure!(
            !p.components()
                .any(|c| c.as_os_str().eq_ignore_ascii_case(".git")),
            "Git 내부 폴더는 공유할 수 없습니다."
        );
        ensure!(
            !p.starts_with(private) && !private.starts_with(&p),
            "앱 데이터 폴더와 상위 폴더는 공유할 수 없습니다."
        );
        let n = p
            .file_name()
            .and_then(|v| v.to_str())
            .context("파일 이름을 확인하세요.")?;
        ensure!(
            valid_path(n)
                && s.insert(
                    n.to_owned(),
                    p.parent().context("상위 폴더가 없습니다.")?.to_owned()
                )
                .is_none(),
            "선택 항목의 이름을 확인하세요."
        );
    }
    Ok(s)
}
pub fn hash_reader(
    r: &mut impl Read,
    length: u64,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<Sha256> {
    let mut h = Sha256::new();
    let mut buf = vec![0; CHUNK];
    let mut left = length;
    while left > 0 {
        check()?;
        let n = left.min(CHUNK as u64) as usize;
        r.read_exact(&mut buf[..n])?;
        h.update(&buf[..n]);
        left -= n as u64;
    }
    Ok(h)
}
pub fn omitted(path: &str, rules: &[String]) -> bool {
    path.split('/').any(|p| {
        let n = path_key(p);
        n == ".git"
            || rules.iter().any(|r| {
                let r = path_key(r);
                if let Some(end) = r.strip_prefix('*') {
                    n.ends_with(end)
                } else if let Some(start) = r.strip_suffix('*') {
                    n.starts_with(start)
                } else {
                    n == r
                }
            })
    })
}
fn scan(
    d: &Dir,
    n: &str,
    path: String,
    out: &mut Vec<Entry>,
    rules: &[String],
    check: &mut impl FnMut() -> Result<()>,
) -> Result<()> {
    check()?;
    if omitted(n, rules) {
        return Ok(());
    }
    ensure!(
        out.len() < COUNT && valid_path(&path),
        "파일 수나 경로 한도를 넘었습니다."
    );
    let m = safe_type(d, n)?;
    let hash = if m.is_file() {
        ensure!(
            m.len() <= LIMIT,
            "파일 하나는 32 GiB까지 전송할 수 있습니다."
        );
        Some(hex::encode(
            hash_reader(&mut regular(d, n)?, m.len(), check)?.finalize(),
        ))
    } else {
        None
    };
    out.push(Entry {
        path: path.clone(),
        size: if m.is_dir() { 0 } else { m.len() },
        hash,
    });
    if m.is_dir() {
        let child = d.open_dir_nofollow(n)?;
        for e in child.entries()? {
            let name = e?
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("파일 이름을 읽을 수 없습니다."))?;
            scan(&child, &name, format!("{path}/{name}"), out, rules, check)?;
        }
    }
    Ok(())
}
pub fn manifest(
    s: &Sources,
    rules: &[String],
    check: &mut impl FnMut() -> Result<()>,
) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for name in s.keys() {
        let (d, n) = source(s, name)?;
        scan(&d, &n, n.clone(), &mut entries, rules, check)?;
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    validate(&entries)?;
    Ok(entries)
}
pub fn validate(entries: &[Entry]) -> Result<u64> {
    ensure!(
        !entries.is_empty() && entries.len() <= COUNT,
        "파일 수가 한도를 넘었습니다."
    );
    let mut seen = HashMap::new();
    let mut total = 0;
    for e in entries {
        ensure!(
            valid_path(&e.path)
                && e.size <= LIMIT
                && e.hash.as_ref().map_or(e.size == 0, |h| digest(h)),
            "파일 경로, 크기 또는 해시가 잘못되었습니다."
        );
        if let Some((p, _)) = e.path.rsplit_once('/') {
            ensure!(
                seen.get(&path_key(p)) == Some(&(p, true)),
                "상위 폴더가 없거나 표기가 다릅니다."
            );
        }
        ensure!(
            seen.insert(path_key(&e.path), (e.path.as_str(), e.hash.is_none()))
                .is_none(),
            "파일 이름이 겹칩니다."
        );
        total += e.size;
    }
    ensure!(total <= LIMIT, "전송 하나는 32 GiB까지 허용합니다.");
    Ok(total)
}
pub fn directory(root: &Dir, path: &str) -> Result<()> {
    let (d, n) = parent(root, path, true)?;
    segment(&d, &n, true)?;
    Ok(())
}
pub fn publish(
    parts: &Dir,
    tmp: &str,
    inbox: &Dir,
    path: &str,
    policy: Policy,
    mut intent: impl FnMut(&str, bool) -> Result<()>,
) -> Result<(String, bool)> {
    let (d, n) = parent(inbox, path, true)?;
    alias_check(&d, &n)?;
    if let Ok(m) = d.symlink_metadata(&n) {
        ensure!(
            m.is_file(),
            "받은 편지함에 같은 이름의 폴더나 링크가 있습니다."
        );
    }
    if matches!(policy, Policy::Overwrite) {
        d.symlink_metadata(&n)
            .ok()
            .map(|_| safe_type(&d, &n))
            .transpose()?;
        intent(&n, false)?;
        parts.rename(tmp, &d, &n)?;
        return Ok((n, false));
    }
    for i in 0..10000 {
        let name = if i == 0 {
            n.clone()
        } else {
            let p = Path::new(&n);
            let ext = p
                .extension()
                .and_then(|v| v.to_str())
                .map(|e| format!(".{e}"))
                .unwrap_or_default();
            format!("{} ({i}){ext}", p.file_stem().unwrap().to_string_lossy())
        };
        ensure!(valid_path(&name), "새 이름이 너무 깁니다.");
        alias_check(&d, &name)?;
        intent(&name, false)?;
        match parts.hard_link(tmp, &d, &name) {
            Ok(()) => {
                parts.remove_file(tmp)?;
                return Ok((name, false));
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if matches!(policy, Policy::Skip) {
                    intent(&n, true)?;
                    parts.remove_file(tmp)?;
                    return Ok((n, true));
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    bail!("빈 이름을 찾지 못했습니다.")
}
pub fn part(
    parts: &Dir,
    n: &str,
    size: u64,
    check: &mut impl FnMut() -> Result<()>,
) -> Result<(File, u64, Sha256)> {
    let mut f = parts
        .open_with(
            n,
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .follow(FollowSymlinks::No),
        )?
        .into_std();
    let len = f.metadata()?.len();
    ensure!(len <= size, "임시 파일 크기가 원본보다 큽니다.");
    let offset = if len == size {
        len
    } else {
        len / CHUNK as u64 * CHUNK as u64
    };
    f.set_len(offset)?;
    f.seek(SeekFrom::Start(0))?;
    let h = hash_reader(&mut f, offset, check)?;
    f.flush()?;
    Ok((f, offset, h))
}

pub fn inbox_page(path: &Path, page: usize) -> Result<Vec<String>> {
    fn collect(dir: &Dir, prefix: &str, offset: &mut usize, out: &mut Vec<String>) -> Result<()> {
        let mut entries = Vec::new();
        for e in dir.entries()? {
            ensure!(entries.len() < 65536, "폴더에 항목이 너무 많습니다.");
            entries.push(e?.file_name());
        }
        entries.sort();
        for name in entries {
            let Some(name) = name.to_str() else { continue };
            let path = if prefix.is_empty() {
                name.into()
            } else {
                format!("{prefix}/{name}")
            };
            if !valid_path(&path) {
                continue;
            }
            let Ok(m) = safe_type(dir, name) else {
                continue;
            };
            if m.is_dir() {
                collect(&dir.open_dir_nofollow(name)?, &path, offset, out)?;
            } else if *offset > 0 {
                *offset -= 1;
            } else {
                out.push(path);
            }
            if out.len() >= 50 {
                break;
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    let mut offset = page.saturating_mul(50);
    collect(&root(path)?, "", &mut offset, &mut out)?;
    Ok(out)
}
