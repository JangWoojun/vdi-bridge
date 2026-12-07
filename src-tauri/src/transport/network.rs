mod transfers;
use super::{
    files::{self, Entry, Policy, Sources, CHUNK},
    tls::{self, Wire},
};
use crate::{
    models::{Kind, Role},
    package::{digest, uuid, Packet, MAX_PACKAGE_BYTES},
    state::Store,
    sync::now,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use transfers::send_files;
const CONTROL: usize = 2 << 20;
fn put<T: Serialize>(w: &mut Wire, v: &T) -> Result<()> {
    let b = serde_json::to_vec(v)?;
    ensure!(b.len() <= CONTROL, "메타데이터가 2 MiB를 넘었습니다.");
    w.write_all(&(b.len() as u32).to_be_bytes())?;
    w.write_all(&b)?;
    w.flush()?;
    Ok(())
}
fn get<T: DeserializeOwned>(w: &mut Wire) -> Result<T> {
    let mut n = [0; 4];
    w.read_exact(&mut n)?;
    let n = u32::from_be_bytes(n) as usize;
    ensure!(n <= CONTROL, "메타데이터 크기 제한을 넘었습니다.");
    let mut b = vec![0; n];
    w.read_exact(&mut b)?;
    Ok(serde_json::from_slice(&b)?)
}
fn ok<T: Serialize>(w: &mut Wire, v: T) -> Result<()> {
    put(w, &Ok::<_, String>(v))
}
#[derive(Serialize, Deserialize)]
enum Refusal {
    Authentication,
    Mapping,
    Capacity,
    Path,
    Transfer,
    Invalid,
}
impl Refusal {
    fn classify(error: &anyhow::Error) -> Self {
        let s = error.to_string();
        if s.contains("인증") || s.contains("승인되지") {
            Self::Authentication
        } else if s.contains("프로젝트") || s.contains("수신 기기") {
            Self::Mapping
        } else if s.contains("한도") || s.contains("공간") || s.contains("MiB") {
            Self::Capacity
        } else if s.contains("경로")
            || s.contains("폴더")
            || s.contains("링크")
            || s.contains("제외")
        {
            Self::Path
        } else if s.contains("전송") || s.contains("원본") || s.contains("해시") {
            Self::Transfer
        } else {
            Self::Invalid
        }
    }
    fn message(self) -> &'static str {
        match self {
            Self::Authentication => "상대 기기에서 페어링을 확인하세요.",
            Self::Mapping => "수신 기기의 프로젝트 매핑과 패키지 대상을 확인하세요.",
            Self::Capacity => "상대 기기의 용량과 파일 수 한도를 확인하세요.",
            Self::Path => "상대 기기의 공유 경로와 제외 규칙을 확인하세요.",
            Self::Transfer => "상대 기기에서 전송 상태와 원본 해시를 확인하세요.",
            Self::Invalid => "상대 기기가 요청을 거부했습니다. 앱 버전과 수신 상태를 확인하세요.",
        }
    }
}
fn reply<T: DeserializeOwned>(w: &mut Wire) -> Result<T> {
    get::<std::result::Result<T, Refusal>>(w)?.map_err(|e| anyhow::anyhow!(e.message()))
}
fn heartbeat(w: &mut Wire, last: &mut Instant) -> Result<()> {
    if last.elapsed() >= Duration::from_secs(1) {
        ok(w, Option::<bool>::None)?;
        *last = Instant::now();
    }
    Ok(())
}
fn ready<T: DeserializeOwned>(w: &mut Wire, mut check: impl FnMut() -> Result<()>) -> Result<T> {
    loop {
        check()?;
        if let Some(v) = reply::<Option<T>>(w)? {
            return Ok(v);
        }
    }
}
#[derive(Serialize, Deserialize)]
enum Hello {
    Probe,
    Authenticate { device: String, signature: String },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Request {
    Ping,
    Packet {
        size: u64,
    },
    Offer {
        id: String,
        entries: Vec<Entry>,
    },
    Shares,
    Browse {
        share: String,
        path: String,
        page: usize,
    },
    Download {
        id: String,
        share: String,
        path: String,
    },
}
#[derive(Clone, Serialize, Deserialize)]
struct Resume {
    offset: u64,
    prefix: String,
    done: bool,
}
type Notify = Arc<dyn Fn(Value) + Send + Sync>;
struct Listener {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
    sockets: Arc<Mutex<HashMap<u64, TcpStream>>>,
}
type Sessions = Arc<Mutex<HashMap<uuid::Uuid, (String, TcpStream)>>>;
struct Lease {
    key: uuid::Uuid,
    sessions: Sessions,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.sessions.lock().unwrap().remove(&self.key);
    }
}
struct Paired {
    wire: Wire,
    _lease: Lease,
}
impl std::ops::Deref for Paired {
    type Target = Wire;
    fn deref(&self) -> &Wire {
        &self.wire
    }
}
impl std::ops::DerefMut for Paired {
    fn deref_mut(&mut self) -> &mut Wire {
        &mut self.wire
    }
}
#[derive(Clone)]
pub struct Network {
    pub store: Store,
    _instance: Arc<fs::File>,
    sessions: Sessions,
    listener: Arc<Mutex<Option<Listener>>>,
    running: Arc<Mutex<HashSet<String>>>,
    notify: Notify,
    pub selection: Arc<Mutex<Vec<PathBuf>>>,
    pub drop_files: Arc<AtomicBool>,
}
struct Job<'a> {
    net: &'a Network,
    id: String,
    peer: String,
    stop: Arc<AtomicBool>,
    last: Instant,
    done: u64,
    total: u64,
}
impl Drop for Job<'_> {
    fn drop(&mut self) {
        self.net.running.lock().unwrap().remove(&self.id);
    }
}
impl Job<'_> {
    fn tick(&mut self, n: u64) -> Result<()> {
        self.done += n;
        ensure!(!self.stop.load(Ordering::Acquire), "수신을 중지했습니다.");
        if n == 0 || self.last.elapsed() >= Duration::from_millis(150) {
            self.net.address(&self.peer)?;
            let status = self.net.status(&self.id)?;
            ensure!(
                !matches!(status.as_str(), "cancelled" | "rejected"),
                "전송을 취소하거나 거절했습니다."
            );
            if self.last.elapsed() >= Duration::from_millis(150) {
                (self.net.notify)(json!({"id":self.id,"done":self.done,"total":self.total}));
                self.last = Instant::now();
            }
        }
        Ok(())
    }
}
impl Network {
    pub fn new(store: Store, notify: Notify) -> Result<Self> {
        let instance = crate::retention::guard(&store, "network.lock", true)?;
        for p in ["inbox", "parts"] {
            fs::create_dir_all(store.1.join(p))?;
        }
        store.db()?.execute_batch("CREATE TABLE IF NOT EXISTS completed_files(id TEXT,idx INTEGER,name TEXT NOT NULL,PRIMARY KEY(id,idx));UPDATE transfers SET status='interrupted' WHERE status='active';")?;
        // 전달 PC에서 켠 수신은 앱을 다시 열어도 이어 간다. 역할을 바꾸면 set_role이 주소를 지운다.
        let saved:Option<String>=store.db()?.query_row("SELECT value FROM preferences WHERE name='host_listener' AND EXISTS(SELECT 1 FROM settings WHERE role='relay')",[],|r|r.get(0)).optional()?;
        let net = Self {
            _instance: Arc::new(instance),
            sessions: Default::default(),
            store,
            listener: Default::default(),
            running: Default::default(),
            notify,
            selection: Default::default(),
            drop_files: Default::default(),
        };
        if let Some(address) = saved {
            if let Err(err) = net.start(&address) {
                net.notice_error("listener", &err.to_string());
            }
        }
        Ok(net)
    }
    pub fn notice_error(&self, id: &str, msg: &str) {
        (self.notify)(json!({"id":id,"error":msg,"refresh":true}));
    }
    pub fn changed(&self) {
        (self.notify)(json!({"refresh":true}));
    }
    fn log(&self, id: &str, status: &str) -> Result<()> {
        self.store.db()?.execute(
            "INSERT INTO netlog(item,status,created) VALUES(?,?,?)",
            params![id, status, now()],
        )?;
        self.changed();
        Ok(())
    }
    pub fn probe(addr: &str) -> Result<String> {
        let (mut w, id) = tls::connect(addr, None)?;
        put(&mut w, &Hello::Probe)?;
        reply::<()>(&mut w)?;
        Ok(id)
    }
    pub fn pair(&self, addr: &str, expected: &str, fingerprint: &str) -> Result<()> {
        ensure!(
            digest(expected)
                && tls::fingerprint(expected)? == fingerprint
                && expected != self.store.device()?,
            "상대 기기 지문을 확인하세요."
        );
        let (mut w, _) = tls::connect(addr, Some(expected.to_owned()))?;
        put(&mut w, &Hello::Probe)?;
        reply::<()>(&mut w)?;
        self.store.db()?.execute(
            "INSERT OR REPLACE INTO peers VALUES(?,?)",
            params![expected, addr],
        )?;
        self.log(expected, "기기 페어링")
    }
    pub fn unpair(&self, peer: &str) -> Result<()> {
        self.store
            .db()?
            .execute("DELETE FROM peers WHERE id=?", [peer])?;
        for (device, socket) in self.sessions.lock().unwrap().values() {
            if device == peer {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
        self.log(peer, "페어링 해제")
    }
    fn address(&self, peer: &str) -> Result<String> {
        self.store
            .db()?
            .query_row("SELECT address FROM peers WHERE id=?", [peer], |r| r.get(0))
            .context("승인되지 않은 기기입니다. 양쪽에서 지문을 대조하고 페어링하세요.")
    }
    fn lease(&self, w: &Wire, peer: &str) -> Result<Lease> {
        let mut sessions = self.sessions.lock().unwrap();
        self.address(peer)?;
        let key = uuid::Uuid::new_v4();
        sessions.insert(key, (peer.into(), w.socket().try_clone()?));
        Ok(Lease {
            key,
            sessions: self.sessions.clone(),
        })
    }
    fn connect(&self, peer: &str) -> Result<Paired> {
        let (mut w, _) = tls::connect(&self.address(peer)?, Some(peer.into()))?;
        let lease = self.lease(&w, peer)?;
        let signature = self.store.sign(&tls::challenge(&w)?);
        put(
            &mut w,
            &Hello::Authenticate {
                device: self.store.device()?,
                signature,
            },
        )?;
        reply::<()>(&mut w)?;
        Ok(Paired {
            wire: w,
            _lease: lease,
        })
    }
    pub fn ping(&self, peer: &str) -> Result<()> {
        let mut w = self.connect(peer)?;
        put(&mut w, &Request::Ping)?;
        reply(&mut w)
    }
    pub fn listening(&self) -> Option<String> {
        self.listener
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.address.to_string())
    }
    pub fn start(&self, bind: &str) -> Result<String> {
        let addr: SocketAddr = std::net::ToSocketAddrs::to_socket_addrs(bind)?
            .find(|addr| tls::private(addr.ip()))
            .context("수신할 사설 IP와 포트를 입력하세요.")?;
        ensure!(
            tls::private(addr.ip()),
            "루프백이나 사설 인터페이스 주소를 지정하세요."
        );
        let mut slot = self.listener.lock().unwrap();
        ensure!(slot.is_none(), "이미 수신 중입니다.");
        let socket = TcpListener::bind(addr)?;
        socket.set_nonblocking(true)?;
        let addr = socket.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let net = self.clone();
        let sockets = Arc::new(Mutex::new(HashMap::new()));
        let active = sockets.clone();
        let thread = thread::spawn(move || {
            let mut sequence = 0;
            while !stop.load(Ordering::Acquire) {
                match socket.accept() {
                    Ok((sock, from))
                        if tls::private(from.ip()) && active.lock().unwrap().len() < 8 =>
                    {
                        let (net, stop, count) = (net.clone(), stop.clone(), active.clone());
                        let Ok(copy) = sock.try_clone() else { continue };
                        sequence += 1;
                        let key = sequence;
                        count.lock().unwrap().insert(key, copy);
                        thread::spawn(move || {
                            if let Ok(mut w) = tls::accept(net.store.3.clone(), sock) {
                                if let Err(e) = net.serve(&mut w, stop) {
                                    let _ = put(&mut w, &Err::<(), _>(Refusal::classify(&e)));
                                }
                            }
                            count.lock().unwrap().remove(&key);
                        });
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25))
                    }
                    Err(_) => break,
                }
            }
        });
        *slot = Some(Listener {
            sockets,
            address: addr,
            stop: flag,
            thread,
        });
        Ok(addr.to_string())
    }
    pub fn stop(&self) {
        if let Some(listener) = self.listener.lock().unwrap().take() {
            listener.stop.store(true, Ordering::Release);
            let _ = listener.thread.join();
            for socket in listener.sockets.lock().unwrap().values() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
    fn serve(&self, w: &mut Wire, stop: Arc<AtomicBool>) -> Result<()> {
        let hello: Hello = get(w)?;
        ensure!(!stop.load(Ordering::Acquire), "수신을 중지했습니다.");
        let Hello::Authenticate { device, signature } = hello else {
            return ok(w, ());
        };
        self.address(&device)?;
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, hex::decode(&device)?)
            .verify(&tls::challenge(w)?, &hex::decode(signature)?)
            .map_err(|_| anyhow::anyhow!("기기 인증에 실패했습니다."))?;
        let _lease = self.lease(w, &device)?;
        ok(w, ())?;
        let req: Request = get(w)?;
        let _guard = crate::retention::guard(&self.store, "maintenance.lock", false)?;
        self.address(&device)?;
        ensure!(!stop.load(Ordering::Acquire), "수신을 중지했습니다.");
        match req {
            Request::Ping => ok(w, ()),
            Request::Packet { size } => {
                ensure!(
                    size <= MAX_PACKAGE_BYTES,
                    "패키지는 64 MiB까지 받을 수 있습니다."
                );
                ok(w, ())?;
                let mut b = Vec::with_capacity(size as usize);
                let mut buf = vec![0; CHUNK];
                while b.len() < size as usize {
                    let n = buf.len().min(size as usize - b.len());
                    w.read_exact(&mut buf[..n])?;
                    b.extend_from_slice(&buf[..n]);
                }
                let p = Packet::decode(&b)?;
                ensure!(
                    matches!(p.m.kind, Kind::Patch | Kind::Receipt),
                    "일반 파일은 파일 공유에서 보내세요."
                );
                if self.store.role().map_err(anyhow::Error::msg)? == Role::Work {
                    ensure!(
                        p.m.recipient == self.store.device()?,
                        "패키지 수신 기기가 다릅니다."
                    );
                    self.store.link(&p.m.project, &p.m.sender)?;
                }
                self.address(&device)?;
                ensure!(!stop.load(Ordering::Acquire), "수신을 중지했습니다.");
                let id = self.store.receive(&b)?;
                self.log(&id, "사설망 패키지 수신")?;
                ok(w, id)
            }
            Request::Offer { id, entries } => {
                let total = files::validate(&entries)?;
                self.register(&id, &device, "in", &entries, "", Policy::Skip)?;
                let mut job = self.job(&id, &device, stop, total)?;
                let start = Instant::now();
                loop {
                    let st = self.status(&id)?;
                    if matches!(st.as_str(), "rejected" | "cancelled") {
                        return ok(w, st);
                    }
                    job.tick(0)?;
                    if st != "pending" {
                        break;
                    }
                    ensure!(
                        start.elapsed() < Duration::from_secs(180),
                        "수락 시간이 지났습니다. 상대가 수락한 뒤 재시도하세요."
                    );
                    ok(w, "pending")?;
                    thread::sleep(Duration::from_millis(350));
                }
                ok(w, "ready")?;
                self.receiving(w, &entries, &mut job)
            }
            Request::Shares => ok(w, self.shares(false)?),
            Request::Browse { share, path, page } => ok(w, self.browse(&share, &path, page)?),
            Request::Download { id, share, path } => {
                ensure!(uuid(&id), "전송 ID를 확인하세요.");
                ensure!(
                    crate::package::valid_path(&path),
                    "공유 폴더의 상대 경로를 확인하세요."
                );
                ensure!(
                    !files::omitted(&path, &self.excludes()?),
                    "공유 제외 항목입니다."
                );
                let base = self.shared(&share)?;
                let (d, n) = files::parent(&files::root(&base)?, &path, false)?;
                files::regular(&d, &n)?;
                let sources = Sources::from([(n, base.join(&path).parent().unwrap().to_owned())]);
                let check = || {
                    ensure!(!stop.load(Ordering::Acquire), "수신을 중지했습니다.");
                    self.address(&device)?;
                    self.shared(&share)?;
                    Ok(())
                };
                let mut last = Instant::now();
                let entries = files::manifest(&sources, &self.excludes()?, &mut || {
                    check()?;
                    heartbeat(w, &mut last)
                })?;
                ok(w, (&id, &entries))?;
                send_files(w, &sources, &entries, &mut |_| check())
            }
        }
    }
    pub fn packet(&self, peer: &str, id: &str) -> Result<()> {
        let _guard = crate::retention::guard(&self.store, "maintenance.lock", false)?;
        let raw = self.store.raw(id)?;
        let mut w = self.connect(peer)?;
        put(
            &mut w,
            &Request::Packet {
                size: raw.len() as u64,
            },
        )?;
        reply::<()>(&mut w)?;
        w.write_all(&raw)?;
        w.flush()?;
        ensure!(
            reply::<String>(&mut w)? == id,
            "패키지 수신 확인이 다릅니다."
        );
        self.store.delivered(id)?;
        self.log(id, "사설망 패키지 전달")
    }
    pub fn excludes(&self) -> Result<Vec<String>> {
        let rules: Option<String> = self
            .store
            .db()?
            .query_row(
                "SELECT value FROM preferences WHERE name='excludes'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(serde_json::from_str(rules.as_deref().unwrap_or(
            r#"[".env*","*.pem","*.key","id_rsa","node_modules"]"#,
        ))?)
    }
    pub fn set_excludes(&self, rules: Vec<String>) -> Result<()> {
        let _lock = crate::retention::guard(&self.store, "maintenance.lock", true)?;
        ensure!(
            rules.len() <= 128
                && rules.iter().all(|r| !r.contains('/')
                    && r != "*"
                    && r.matches('*').count() <= 1
                    && (!r.contains('*') || r.starts_with('*') || r.ends_with('*'))
                    && crate::package::valid_path(&r.replace('*', "x"))),
            "한 줄에 파일 이름 하나를 입력하세요. *는 맨 앞이나 끝에 한 번만 쓸 수 있습니다."
        );
        self.store.db()?.execute(
            "INSERT OR REPLACE INTO preferences VALUES('excludes',?)",
            [serde_json::to_string(&rules)?],
        )?;
        Ok(())
    }
    pub fn add_share(&self, path: &Path) -> Result<()> {
        let paths = [path.to_owned()];
        files::selected(&paths, &self.store.1)?;
        let p = dunce::canonicalize(path)?;
        for root in self.store.storage_roots()? {
            ensure!(
                !p.starts_with(&root) && !root.starts_with(&p),
                "받은 편지함 바깥을 선택하세요."
            );
        }
        files::root(&p)?;
        self.store.db()?.execute(
            "INSERT INTO shares VALUES(?,?)",
            params![
                uuid::Uuid::new_v4().to_string(),
                p.to_str().context("폴더 이름을 확인하세요.")?
            ],
        )?;
        Ok(())
    }
    fn shared(&self, id: &str) -> Result<PathBuf> {
        let root: String =
            self.store
                .db()?
                .query_row("SELECT root FROM shares WHERE id=?", [id], |r| r.get(0))?;
        Ok(root.into())
    }
    pub fn shares(&self, local: bool) -> Result<Vec<(String, String)>> {
        let db = self.store.db()?;
        let mut q = db.prepare("SELECT id,root FROM shares ORDER BY root LIMIT 256")?;
        let mut rows = q.query([])?;
        let mut list = Vec::new();
        while let Some(r) = rows.next()? {
            let path: String = r.get(1)?;
            list.push((
                r.get(0)?,
                if local {
                    path
                } else {
                    Path::new(&path)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into()
                },
            ));
        }
        Ok(list)
    }
    fn browse(&self, id: &str, path: &str, page: usize) -> Result<Vec<(String, bool)>> {
        let rules = self.excludes()?;
        ensure!(!files::omitted(path, &rules), "공유 제외 항목입니다.");
        let root = files::root(&self.shared(id)?)?;
        let dir = if path.is_empty() {
            root
        } else {
            let (d, n) = files::parent(&root, path, false)?;
            use cap_fs_ext::DirExt;
            files::safe_type(&d, &n)?;
            d.open_dir_nofollow(n)?
        };
        let mut out = Vec::new();
        for e in dir.entries()? {
            let e = e?;
            let n = e.file_name().into_string().unwrap_or_default();
            let t = e.file_type()?;
            if !files::omitted(&n, &rules)
                && crate::package::valid_path(&n)
                && (t.is_dir() || t.is_file())
            {
                ensure!(out.len() < 65536, "폴더에 항목이 너무 많습니다.");
                out.push((n, t.is_dir()));
            }
        }
        out.sort();
        Ok(out
            .into_iter()
            .skip(page.saturating_mul(50))
            .take(50)
            .collect())
    }
    pub fn remote(&self, peer: &str, share: &str, path: &str, page: usize) -> Result<Value> {
        let mut w = self.connect(peer)?;
        let req = if share.is_empty() {
            Request::Shares
        } else {
            Request::Browse {
                share: share.into(),
                path: path.into(),
                page,
            }
        };
        put(&mut w, &req)?;
        reply(&mut w)
    }
}
#[cfg(test)]
mod tests;
