use super::tls;
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

fn magic_name(name: &str) -> bool {
    name.len() <= 253
        && name.ends_with(".ts.net")
        && name.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

#[derive(Serialize)]
pub struct Invite<'a> {
    address: &'a str,
    device: &'a str,
    fingerprint: &'a str,
}
impl<'a> Invite<'a> {
    pub fn parse(text: &'a str) -> Result<Self> {
        ensure!(text.len() <= 512, "초대문이 너무 깁니다.");
        ensure!(
            text.bytes().all(|b| b == b' ' || b.is_ascii_graphic()),
            "초대문은 한 줄로 입력하세요."
        );
        let fields: Vec<_> = text.split(' ').collect();
        let ["VDIBRIDGE-PAIR/1", a, d, f] = fields.as_slice() else {
            anyhow::bail!("페어링 초대문 형식을 확인하세요.")
        };
        let address = a.strip_prefix("address=").context("주소가 없습니다.")?;
        let device = d.strip_prefix("device=").context("기기 ID가 없습니다.")?;
        let fingerprint = f.strip_prefix("fingerprint=").context("지문이 없습니다.")?;
        let private = address
            .parse::<SocketAddr>()
            .is_ok_and(|s| s.port() != 0 && tls::private(s.ip()));
        let dns = address.rsplit_once(':').is_some_and(|(host, port)| {
            magic_name(host)
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|p| p != 0)
        });
        ensure!(
            (private || dns) && tls::fingerprint(device)? == fingerprint,
            "초대문의 주소와 기기 지문을 확인하세요."
        );
        Ok(Self {
            address,
            device,
            fingerprint,
        })
    }
}
pub fn invite(listener: Option<&str>, device: &str) -> Result<Option<String>> {
    let fp = tls::fingerprint(device)?;
    Ok(listener
        .map(|addr| format!("VDIBRIDGE-PAIR/1 address={addr} device={device} fingerprint={fp}")))
}
#[derive(Serialize)]
pub struct Candidate {
    label: String,
    address: String,
    kind: &'static str,
}
#[derive(Serialize)]
pub struct Peer {
    name: String,
    address: String,
    online: bool,
}
#[derive(Serialize)]
pub struct Info {
    listen_candidates: Vec<Candidate>,
    tailscale_peers: Vec<Peer>,
    pub pair_invite: Option<String>,
}
fn tail_address(node: &Value) -> Option<String> {
    let name = node["DNSName"].as_str().unwrap_or("").trim_end_matches('.');
    if magic_name(name) {
        return Some(format!("{name}:47321"));
    }
    node["TailscaleIPs"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|s| s.parse::<Ipv4Addr>().ok())
        .find(|ip| u32::from(*ip) >> 22 == 0x191)
        .map(|ip| format!("{ip}:47321"))
}
pub fn discover(
    ips: impl Iterator<Item = IpAddr>,
    status: &Value,
    pair_invite: Option<String>,
) -> Info {
    let mut candidates = Vec::new();
    let mut add = |address: String, kind, title| {
        candidates.push(Candidate {
            label: format!("{title} ({address})"),
            address,
            kind,
        })
    };
    for ip in ips.chain([IpAddr::V4(Ipv4Addr::LOCALHOST)]) {
        let IpAddr::V4(v) = ip else { continue };
        let (kind, title) = if v == Ipv4Addr::LOCALHOST {
            ("loopback", "이 PC 내부 테스트")
        } else if v.is_private() {
            ("lan", "사내 LAN")
        } else if u32::from(v) >> 22 == 0x191 {
            ("tailscale", "Tailscale")
        } else {
            continue;
        };
        add(format!("{v}:47321"), kind, title);
    }
    let mut peers = Vec::new();
    if status["BackendState"] == "Running" {
        if let Some(address) = tail_address(&status["Self"]) {
            add(address, "tailscale", "Tailscale");
        }
        if let Some(nodes) = status["Peer"].as_object() {
            for n in nodes.values() {
                if let Some(address) = tail_address(n) {
                    peers.push(Peer {
                        name: n["HostName"].as_str().unwrap_or(&address).to_owned(),
                        address,
                        online: n["Online"].as_bool().unwrap_or(false),
                    });
                }
            }
        }
    }
    candidates.sort_by(|a, b| a.address.cmp(&b.address));
    candidates.dedup_by(|a, b| a.address == b.address);
    Info {
        listen_candidates: candidates,
        tailscale_peers: peers,
        pair_invite,
    }
}
