use crate::models::*;
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io::Read, path::Path};
use unicode_normalization::UnicodeNormalization;
pub const MAX_PACKAGE_BYTES: u64 = 64 << 20;
pub const MAX_ENTRIES: usize = 4096;
pub const MAX_CHUNK_BYTES: usize = 48 << 10;

pub fn sha256(bytes: &[u8]) -> Result<String> {
    let mut hasher = Sha256::new();
    crate::git_engine::running()?;
    for chunk in bytes.chunks(256 << 10) {
        crate::git_engine::running()?;
        hasher.update(chunk);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
pub fn path_key(p: &str) -> String {
    p.nfc().collect::<String>().to_lowercase()
}
pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && path.split('/').all(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            let reserved = matches!(
                stem.as_str(),
                "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
            ) || ["COM", "LPT"].iter().any(|p| {
                stem.strip_prefix(p).is_some_and(|s| {
                    matches!(
                        s,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            });
            !reserved
                && !part.is_empty()
                && part.len() <= 255
                && !part.ends_with([' ', '.'])
                && !part.eq_ignore_ascii_case(".git")
                && !part.contains(['\\', ':', '<', '>', '"', '|', '?', '*', '~'])
                && !part.chars().any(char::is_control)
        })
}
pub const MAX_MANIFEST: usize = 1 << 20;
pub fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn uuid(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok_and(|u| u.to_string() == s)
}
pub fn excluded(path: &str) -> bool {
    path.split('/').any(|c| {
        let n = c.to_ascii_lowercase();
        matches!(
            n.as_str(),
            ".git"
                | "node_modules"
                | "build"
                | "target"
                | "dist"
                | ".ssh"
                | ".aws"
                | ".npmrc"
                | ".netrc"
                | "credentials"
                | "credentials.json"
                | ".gitmodules"
                | ".gnupg"
                | "secrets.json"
                | "secrets.yaml"
                | "secrets.yml"
        ) || n.starts_with(".env")
            || n.starts_with("id_dsa")
            || n.starts_with("id_rsa")
            || n.starts_with("id_ed25519")
            || n.starts_with("id_ecdsa")
            || n.ends_with(".pem")
            || n.ends_with(".key")
            || n.ends_with(".p12")
            || n.ends_with(".pfx")
    })
}
impl Selection {
    pub fn contains(&self, p: &str) -> bool {
        !excluded(p)
            && (self.include.is_empty() || self.include.iter().any(|x| x == p))
            && !self.exclude.iter().any(|x| x == p)
    }
    pub fn scope(&self) -> &str {
        if self.include.is_empty() && self.exclude.is_empty() {
            "full"
        } else {
            "partial"
        }
    }
    pub fn check(&self) -> Result<()> {
        for list in [&self.include, &self.exclude, &self.new_files] {
            ensure!(
                list.len() <= MAX_ENTRIES && list.iter().all(|p| valid_path(p)),
                "선택한 파일의 경로나 개수를 확인하세요."
            );
        }
        Ok(())
    }
}
pub fn bounded_file(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        std::fs::symlink_metadata(path)
            .with_context(|| format!("파일이 없습니다. {}", path.display()))?
            .is_file(),
        "일반 파일을 선택하세요: {}",
        path.display()
    );
    let f = std::fs::File::open(path)
        .with_context(|| format!("파일을 열 수 없습니다. {}", path.display()))?;
    let n = f.metadata()?.len();
    ensure!(
        n <= MAX_PACKAGE_BYTES,
        "파일 크기 {n}바이트가 상한 {MAX_PACKAGE_BYTES}바이트를 넘습니다."
    );
    let mut b = Vec::new();
    f.take(MAX_PACKAGE_BYTES + 1).read_to_end(&mut b)?;
    ensure!(
        b.len() as u64 <= MAX_PACKAGE_BYTES,
        "읽는 동안 파일 크기가 상한을 넘었습니다."
    );
    Ok(b)
}
pub struct Packet {
    pub m: Manifest,
    pub body: Vec<u8>,
    pub manifest_hash: String,
    pub wire_bytes: usize,
}
impl Packet {
    pub fn encode(
        m: &Manifest,
        b: &[u8],
        key: &ring::signature::Ed25519KeyPair,
    ) -> Result<Vec<u8>> {
        let h = serde_json::to_vec(m)?;
        ensure!(
            h.len() <= MAX_MANIFEST && (68 + h.len() + b.len()) as u64 <= MAX_PACKAGE_BYTES,
            "패키지 {}바이트, 상한 {}바이트",
            68 + h.len() + b.len(),
            MAX_PACKAGE_BYTES
        );
        let mut out = (h.len() as u32).to_be_bytes().to_vec();
        let signature = key.sign(&h);
        out.extend(h);
        out.extend(b);
        out.extend(signature.as_ref());
        Ok(out)
    }
    pub fn decode(raw: &[u8]) -> Result<Self> {
        ensure!(
            raw.len() as u64 <= MAX_PACKAGE_BYTES,
            "패키지 {}바이트, 상한 {}바이트",
            raw.len(),
            MAX_PACKAGE_BYTES
        );
        let prefix = raw.get(..4).context("패키지 길이 헤더가 잘렸습니다.")?;
        let n = u32::from_be_bytes(prefix.try_into()?) as usize;
        ensure!(n <= MAX_MANIFEST, "메타데이터 상한은 1 MiB입니다.");
        let h = raw
            .get(4..4 + n)
            .context("패키지 메타데이터가 잘렸습니다.")?;
        let end = raw
            .len()
            .checked_sub(64)
            .filter(|end| *end >= 4 + n)
            .context("패키지 끝의 기기 서명이 잘렸습니다.")?;
        let b = &raw[4 + n..end];
        let m: Manifest =
            serde_json::from_slice(h).context("패키지 메타데이터를 읽을 수 없습니다.")?;
        ensure!(
            m.version == 1
                && uuid(&m.id)
                && digest(&m.sender)
                && digest(&m.recipient)
                && !m.project.trim().is_empty()
                && m.project.len() <= 256,
            "버전 또는 패키지·프로젝트·기기 ID를 확인하세요."
        );
        ensure!(
            m.bytes == b.len() as u64,
            "패키지 길이 불일치: 예상 {}바이트, 실제 {}바이트",
            m.bytes,
            b.len()
        );
        ensure!(
            sha256(b)? == m.payload_sha256,
            "페이로드 SHA-256이 일치하지 않습니다. 다시 가져오세요."
        );
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, hex::decode(&m.sender)?)
            .verify(h, &raw[end..])
            .map_err(|_| {
                anyhow::anyhow!("기기 서명이 올바르지 않습니다. 원본 패키지를 다시 가져오세요.")
            })?;
        m.selection.check()?;
        ensure!(
            m.scope == m.selection.scope()
                && digest(&m.base)
                && digest(&m.target)
                && digest(&m.anchor)
                && m.epoch >= 0,
            "범위 또는 스냅샷 ID가 잘못되었습니다."
        );
        ensure!(m.files.len() <= MAX_ENTRIES, "파일 수 상한을 넘었습니다.");
        let mut seen = HashSet::new();
        for f in &m.files {
            ensure!(
                valid_path(&f.path)
                    && m.selection.contains(&f.path)
                    && seen.insert(path_key(&f.path))
                    && f.before != f.after,
                "중복되거나 허용되지 않은 파일입니다. {}",
                f.path
            );
            for v in [&f.before, &f.after].into_iter().flatten() {
                ensure!(
                    digest(&v.sha256)
                        && v.bytes <= MAX_PACKAGE_BYTES
                        && matches!(v.mode, 0o100644 | 0o100755),
                    "파일 크기, 모드 또는 해시를 확인하세요."
                );
            }
        }
        match m.kind {
            Kind::Receipt => {
                let r = m
                    .receipt
                    .as_ref()
                    .context("완료 코드에 원본 패키지 정보가 없습니다.")?;
                ensure!(
                    uuid(&r.package)
                        && digest(&r.manifest_sha256)
                        && b.is_empty()
                        && m.files.is_empty(),
                    "잘못된 완료 코드입니다."
                );
            }
            Kind::Patch => ensure!(
                m.receipt.is_none() && !m.files.is_empty() && b.starts_with(b"diff --git "),
                "Git 패치와 변경 목록을 확인하세요."
            ),
            Kind::Files => {
                ensure!(
                    m.receipt.is_none() && !m.files.is_empty(),
                    "파일 목록이 없습니다."
                );
                let mut rest = b;
                for f in &m.files {
                    let a = f.after.as_ref().context("파일 내용이 없습니다.")?;
                    let data = rest.get(..a.bytes as usize).context("파일이 잘렸습니다.")?;
                    ensure!(sha256(data)? == a.sha256, "파일 해시 불일치: {}", f.path);
                    rest = &rest[data.len()..];
                }
                ensure!(rest.is_empty(), "파일 끝에 추가 데이터가 있습니다.");
            }
        }
        Ok(Self {
            m,
            body: b.to_vec(),
            manifest_hash: sha256(h)?,
            wire_bytes: raw.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_paths() {
        assert!(valid_path("문서/hello world.md"));
        for p in [
            "../a",
            "/a",
            "C:/a",
            "a\\b",
            "a/.GiT/index",
            "a:stream",
            "CON.txt",
            "x//y",
            "a.",
        ] {
            assert!(!valid_path(p), "{p}")
        }
    }
}
