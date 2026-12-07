pub mod discovery;
use crate::{
    models::Kind,
    package::{sha256, uuid, Packet, MAX_CHUNK_BYTES, MAX_PACKAGE_BYTES},
};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
const PREFIX: &str = "VDIBRIDGE/1 ";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    package: String,
    index: usize,
    count: usize,
    bytes: usize,
    chunk_sha256: String,
    package_sha256: String,
    data: String,
}
pub fn envelope(raw: &[u8], split: bool, index: usize) -> Result<(String, usize)> {
    let p = Packet::decode(raw)?;
    ensure!(
        p.m.kind != Kind::Files,
        "일반 파일은 패키지 파일로 전달하세요."
    );
    let size = if split { MAX_CHUNK_BYTES } else { raw.len() };
    let count = raw.len().div_ceil(size);
    ensure!(index < count, "조각 번호를 확인하세요.");
    let b = &raw[index * size..raw.len().min((index + 1) * size)];
    let e = Envelope {
        package: p.m.id,
        index,
        count,
        bytes: raw.len(),
        chunk_sha256: sha256(b)?,
        package_sha256: sha256(raw)?,
        data: STANDARD.encode(b),
    };
    Ok((format!("{PREFIX}{}", serde_json::to_string(&e)?), count))
}
pub fn assemble(text: &str) -> Result<Vec<u8>> {
    ensure!(
        text.len() <= MAX_PACKAGE_BYTES as usize * 2,
        "클립보드 텍스트 {}바이트가 상한 {}바이트를 넘습니다.",
        text.len(),
        MAX_PACKAGE_BYTES * 2
    );
    let mut parts = BTreeMap::new();
    let mut identity = None;
    let mut total = 0usize;
    for line in text.lines().filter(|s| !s.trim().is_empty()) {
        crate::git_engine::running()?;
        let e: Envelope = serde_json::from_str(
            line.trim()
                .strip_prefix(PREFIX)
                .context("VDIBRIDGE/1 코드를 붙여 넣으세요.")?,
        )
        .context("전달 코드가 잘렸거나 손상되었습니다.")?;
        ensure!(
            uuid(&e.package)
                && e.bytes > 0
                && e.bytes <= MAX_PACKAGE_BYTES as usize
                && (e.count == 1 || e.count == e.bytes.div_ceil(MAX_CHUNK_BYTES))
                && e.index < e.count,
            "패키지 크기 {}바이트, 상한 {}바이트. 조각 번호와 개수를 확인하세요.",
            e.bytes,
            MAX_PACKAGE_BYTES
        );
        let key = (e.package, e.package_sha256, e.count, e.bytes);
        if identity.get_or_insert(key.clone()) != &key {
            bail!("서로 다른 패키지의 조각이 섞였습니다.")
        }
        let expected = if e.count == 1 {
            e.bytes
        } else {
            MAX_CHUNK_BYTES.min(e.bytes - e.index * MAX_CHUNK_BYTES)
        };
        ensure!(
            e.data.len() == expected.div_ceil(3) * 4,
            "{}번 조각 길이가 다릅니다. 예상 원본 {}바이트",
            e.index + 1,
            expected
        );
        let b = STANDARD
            .decode(e.data)
            .context("Base64 조각이 손상되었습니다.")?;
        ensure!(
            b.len() == expected && sha256(&b)? == e.chunk_sha256,
            "{}번 조각 해시가 다릅니다.",
            e.index + 1
        );
        total += b.len();
        ensure!(
            parts.insert(e.index, b).is_none(),
            "{}번 조각이 중복되었습니다.",
            e.index + 1
        );
    }
    let (id, hash, count, n) = identity.context("붙여 넣은 조각이 없습니다.")?;
    ensure!(
        parts.len() == count,
        "조각 누락: {count}개 중 {}개 수신",
        parts.len()
    );
    let b: Vec<_> = parts.into_values().flatten().collect();
    ensure!(
        total == n && sha256(&b)? == hash,
        "전체 패키지 SHA-256이 다릅니다."
    );
    let p = Packet::decode(&b)?;
    ensure!(
        p.m.id == id && p.m.kind != Kind::Files,
        "전달 코드의 ID나 종류가 잘못되었습니다."
    );
    Ok(b)
}

pub mod files;
pub mod network;
pub mod tls;
