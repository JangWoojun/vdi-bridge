use anyhow::{anyhow, ensure, Context, Result};
use ring::signature::{UnparsedPublicKey, ED25519};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    server::AlwaysResolvesServerRawPublicKeys,
    sign::CertifiedKey,
    ClientConfig, ClientConnection, Connection, DigitallySignedStruct, Error, ServerConfig,
    ServerConnection, SignatureScheme, StreamOwned,
};
use std::{
    net::{IpAddr, TcpStream, ToSocketAddrs},
    sync::Arc,
    time::Duration,
};
const SPKI: &[u8] = &[
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0,
];
pub fn fingerprint(device: &str) -> Result<String> {
    ensure!(
        crate::package::digest(device),
        "기기 공개키 형식이 잘못되었습니다."
    );
    crate::package::sha256(&[SPKI, &hex::decode(device)?].concat())
}
const ALPN: &[u8] = b"vdibridge/1";
pub enum Wire {
    Client(Box<StreamOwned<ClientConnection, TcpStream>>),
    Server(Box<StreamOwned<ServerConnection, TcpStream>>),
}
impl Wire {
    pub fn socket(&self) -> &TcpStream {
        match self {
            Self::Client(w) => &w.sock,
            Self::Server(w) => &w.sock,
        }
    }
}
impl std::io::Read for Wire {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Client(w) => w.read(b),
            Self::Server(w) => w.read(b),
        }
    }
}
impl std::io::Write for Wire {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Client(w) => w.write(b),
            Self::Server(w) => w.write(b),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Client(w) => w.flush(),
            Self::Server(w) => w.flush(),
        }
    }
}
#[allow(deprecated)] // TLS 1.3 with the same ring provider used for the stored Ed25519 identity.
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
fn invalid() -> Error {
    Error::General("상대 기기 공개키 또는 서명이 일치하지 않습니다.".into())
}
fn raw(cert: &CertificateDer<'_>) -> std::result::Result<[u8; 32], Error> {
    cert.as_ref()
        .strip_prefix(SPKI)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(invalid)
}
#[derive(Debug)]
struct Pin(Option<String>);
impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, Error> {
        let id = hex::encode(raw(cert)?);
        if !chain.is_empty() || self.0.as_ref().is_some_and(|pin| pin != &id) {
            return Err(invalid());
        }
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        Err(invalid())
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        if sig.scheme != SignatureScheme::ED25519 {
            return Err(invalid());
        }
        UnparsedPublicKey::new(&ED25519, raw(cert)?)
            .verify(msg, sig.signature())
            .map_err(|_| invalid())?;
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}
pub fn config(key: &[u8], public: &[u8]) -> Result<Arc<ServerConfig>> {
    let p = provider();
    let signing = p
        .key_provider
        .load_private_key(PrivatePkcs8KeyDer::from(key.to_vec()).into())?;
    let cert = CertifiedKey::new(vec![CertificateDer::from([SPKI, public].concat())], signing);
    let mut cfg = ServerConfig::builder_with_provider(p)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(Arc::new(
            cert,
        ))));
    cfg.alpn_protocols = vec![ALPN.to_vec()];
    cfg.send_tls13_tickets = 0;
    Ok(Arc::new(cfg))
}
pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback() || u32::from(v) >> 22 == 0x191,
        IpAddr::V6(v) => v.is_loopback() || v.segments()[0] & 0xfe00 == 0xfc00,
    }
}
fn handshake(connection: Connection, sock: TcpStream) -> Result<Wire> {
    let t = Some(Duration::from_secs(10));
    sock.set_nonblocking(false)?;
    sock.set_read_timeout(t)?;
    sock.set_write_timeout(t)?;
    sock.set_nodelay(true)?;
    let mut c = connection;
    let mut sock = sock;
    while c.is_handshaking() {
        c.complete_io(&mut sock)?;
    }
    ensure!(
        c.alpn_protocol() == Some(ALPN),
        "상대가 VDI Bridge 프로토콜을 지원하지 않습니다."
    );
    Ok(match c {
        Connection::Client(c) => Wire::Client(Box::new(StreamOwned::new(c, sock))),
        Connection::Server(c) => Wire::Server(Box::new(StreamOwned::new(c, sock))),
    })
}
pub fn accept(cfg: Arc<ServerConfig>, sock: TcpStream) -> Result<Wire> {
    handshake(ServerConnection::new(cfg)?.into(), sock)
}
pub fn connect(addr: &str, pin: Option<String>) -> Result<(Wire, String)> {
    ensure!(addr.len() <= 255, "주소가 너무 깁니다.");
    let mut cfg = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pin(pin)))
        .with_no_client_auth();
    cfg.alpn_protocols = vec![ALPN.to_vec()];
    let sock = addr
        .to_socket_addrs()?
        .filter(|a| private(a.ip()))
        .take(8)
        .find_map(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).ok())
        .context("사설 주소로 연결할 수 없습니다. 상대 수신 설정과 포트를 확인하세요.")?;
    let w = handshake(
        ClientConnection::new(Arc::new(cfg), ServerName::try_from("vdibridge.local")?)?.into(),
        sock,
    )?;
    let Wire::Client(client) = &w else {
        unreachable!()
    };
    let cert = client
        .conn
        .peer_certificates()
        .and_then(|c| c.first())
        .context("서버 공개키가 없습니다.")?;
    let id = hex::encode(raw(cert)?);
    Ok((w, id))
}
pub fn challenge(w: &Wire) -> Result<[u8; 32]> {
    match w {
        Wire::Client(w) => {
            w.conn
                .export_keying_material([0; 32], b"EXPORTER-vdibridge-client-v1", None)
        }
        Wire::Server(w) => {
            w.conn
                .export_keying_material([0; 32], b"EXPORTER-vdibridge-client-v1", None)
        }
    }
    .map_err(|e| anyhow!(e))
}
