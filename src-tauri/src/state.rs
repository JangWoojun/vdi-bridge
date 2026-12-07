use crate::models::Role;
use anyhow::{anyhow, Result};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use rusqlite::{Connection, OptionalExtension};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Store(
    pub Arc<Mutex<Connection>>,
    pub std::path::PathBuf,
    Arc<Ed25519KeyPair>,
    pub Arc<rustls::ServerConfig>,
    pub String,
);
impl Store {
    #[cfg(test)]
    pub fn open(dir: &Path) -> Result<Self> {
        Self::open_with_role(dir, Role::Work, false)
    }
    pub fn desktop(dir: &Path) -> Result<Self> {
        let old = dir
            .with_file_name("com.vdibridge.app")
            .join("state.sqlite3");
        let role = if !dir.join("state.sqlite3").exists() && old.is_file() {
            let db = Connection::open_with_flags(old, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let value: String =
                db.query_row("SELECT role FROM settings WHERE id=1", [], |r| r.get(0))?;
            if value == "relay" {
                Role::Relay
            } else {
                Role::Work
            }
        } else {
            Role::Work
        };
        Self::open_with_role(dir, role, true)
    }
    fn open_with_role(dir: &Path, role: Role, native: bool) -> Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        let mut db = Connection::open(dir.join("state.sqlite3"))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
        BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS settings (id INTEGER PRIMARY KEY CHECK(id=1), role TEXT NOT NULL CHECK(role IN ('work','relay')));
        CREATE TABLE IF NOT EXISTS projects (id TEXT PRIMARY KEY, root TEXT NOT NULL UNIQUE);
        CREATE TABLE IF NOT EXISTS devices (id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL UNIQUE);
        CREATE TABLE IF NOT EXISTS snapshots (project TEXT, peer TEXT, baseline TEXT NOT NULL, PRIMARY KEY(project,peer));
        CREATE TABLE IF NOT EXISTS history (seq INTEGER PRIMARY KEY, package TEXT NOT NULL, status TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS receipts (package TEXT, peer TEXT, status TEXT, digest TEXT NOT NULL, PRIMARY KEY(package,peer,status));
        CREATE TABLE IF NOT EXISTS identity (id INTEGER PRIMARY KEY CHECK(id=1), signing_key BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS links (project TEXT,peer TEXT,root TEXT NOT NULL,authority TEXT NOT NULL,baseline TEXT NOT NULL,epoch INTEGER NOT NULL DEFAULT 0, omitted TEXT NOT NULL DEFAULT '[]', PRIMARY KEY(project,peer));
        CREATE TABLE IF NOT EXISTS terminal_links(project TEXT,peer TEXT,tree TEXT NOT NULL,PRIMARY KEY(project,peer));
        CREATE TABLE IF NOT EXISTS sent_chunks (packet TEXT,idx INTEGER,PRIMARY KEY(packet,idx));
        CREATE TABLE IF NOT EXISTS packets (id TEXT PRIMARY KEY,status TEXT NOT NULL,digest TEXT NOT NULL,direction TEXT NOT NULL,epoch INTEGER NOT NULL,ack TEXT);
        COMMIT;")?;
        db.execute(
            "INSERT OR IGNORE INTO settings VALUES(1,?)",
            [if role == Role::Relay { "relay" } else { "work" }],
        )?;
        db.execute_batch("PRAGMA secure_delete=ON;
        CREATE TABLE IF NOT EXISTS delivery(packet TEXT PRIMARY KEY);
        INSERT OR IGNORE INTO delivery SELECT package FROM history WHERE status='delivered';
        CREATE TABLE IF NOT EXISTS key_location(location TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS peers(id TEXT PRIMARY KEY,address TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS shares(id TEXT PRIMARY KEY,root TEXT NOT NULL UNIQUE);
        CREATE TABLE IF NOT EXISTS transfers(id TEXT PRIMARY KEY,peer TEXT NOT NULL,direction TEXT NOT NULL,manifest TEXT NOT NULL,source TEXT NOT NULL,status TEXT NOT NULL,policy TEXT NOT NULL,updated INTEGER NOT NULL,detail TEXT NOT NULL DEFAULT '');
        CREATE TABLE IF NOT EXISTS storage_roots(root TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS preferences(name TEXT PRIMARY KEY,value TEXT NOT NULL);
        INSERT OR IGNORE INTO preferences VALUES('mode','clipboard');
        CREATE TABLE IF NOT EXISTS publishing(id TEXT,idx INTEGER,name TEXT NOT NULL,skipped INTEGER NOT NULL,PRIMARY KEY(id,idx));
        CREATE TABLE IF NOT EXISTS skipped_files(id TEXT,idx INTEGER,PRIMARY KEY(id,idx));
        CREATE TABLE IF NOT EXISTS transfer_location(id TEXT PRIMARY KEY,root TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS retention(id INTEGER PRIMARY KEY,days INTEGER NOT NULL,bytes INTEGER NOT NULL);
        INSERT OR IGNORE INTO retention VALUES(1,30,4294967296);
        CREATE TABLE IF NOT EXISTS history_time(seq INTEGER PRIMARY KEY,created INTEGER NOT NULL);
        INSERT OR IGNORE INTO history_time SELECT seq,unixepoch() FROM history;
        CREATE TRIGGER IF NOT EXISTS history_clock AFTER INSERT ON history BEGIN INSERT OR REPLACE INTO history_time VALUES(NEW.seq,unixepoch()); END;
        CREATE TABLE IF NOT EXISTS netlog(seq INTEGER PRIMARY KEY,item TEXT NOT NULL,status TEXT NOT NULL,created INTEGER NOT NULL);")?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS project_profiles(
            project TEXT NOT NULL, peer TEXT NOT NULL, profile TEXT NOT NULL, PRIMARY KEY(project,peer));
            INSERT INTO project_profiles(project,peer,profile)
            SELECT l.project,l.peer,json_object('target_env',CASE WHEN t.tree IS NULL THEN 'app' ELSE 'vdi_terminal' END,
                'delivery_mode',(SELECT value FROM preferences WHERE name='mode'),'relay_peer',NULL)
            FROM links l LEFT JOIN terminal_links t USING(project,peer)
            WHERE NOT EXISTS(SELECT 1 FROM project_profiles p WHERE p.project=l.project AND p.peer=l.peer);")?;
        let location: Option<String> = tx
            .query_row("SELECT location FROM key_location", [], |r| r.get(0))
            .optional()?;
        let legacy: Option<Vec<u8>> = tx
            .query_row("SELECT signing_key FROM identity WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()?;
        let dir = dunce::canonicalize(dir)?;
        let (bytes, location) = identity(&dir, location.as_deref(), legacy.as_deref(), native)?;
        let key = Ed25519KeyPair::from_pkcs8(&bytes)
            .map_err(|_| anyhow!("기기 서명 키가 손상되었습니다."))?;
        let cfg = crate::transport::tls::config(&bytes, key.public_key().as_ref())?;
        tx.execute("DELETE FROM identity", [])?;
        tx.execute("DELETE FROM key_location", [])?;
        tx.execute("INSERT INTO key_location VALUES(?)", [&location])?;
        tx.commit()?;
        if legacy.is_some() {
            db.execute_batch(
                "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
            )?;
        }
        Ok(Self(
            Arc::new(Mutex::new(db)),
            dir,
            Arc::new(key),
            cfg,
            location,
        ))
    }
    pub fn sign(&self, b: &[u8]) -> String {
        hex::encode(self.2.sign(b).as_ref())
    }
    pub fn device(&self) -> Result<String> {
        Ok(hex::encode(self.2.public_key().as_ref()))
    }
    pub fn encode(&self, m: &crate::models::Manifest, b: &[u8]) -> Result<Vec<u8>> {
        crate::package::Packet::encode(m, b, &self.2)
    }
    pub fn role(&self) -> Result<Role, String> {
        self.0
            .lock()
            .map_err(|e| e.to_string())?
            .query_row("SELECT role FROM settings WHERE id=1", [], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| e.to_string())
            .and_then(|s| match s.as_str() {
                "work" => Ok(Role::Work),
                "relay" => Ok(Role::Relay),
                _ => Err("저장된 역할을 읽을 수 없습니다.".into()),
            })
    }
    pub fn set_role(&self, role: Role) -> Result<Role, String> {
        let value = match role {
            Role::Work => "work",
            Role::Relay => "relay",
        };
        let mut db = self.0.lock().map_err(|e| e.to_string())?;
        let tx = db.transaction().map_err(|e| e.to_string())?;
        tx.execute("UPDATE settings SET role=? WHERE id=1", [value])
            .map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM preferences WHERE name IN ('preset','host_listener')",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(role)
    }
}
fn identity(
    dir: &Path,
    location: Option<&str>,
    old: Option<&[u8]>,
    native: bool,
) -> Result<(Vec<u8>, String)> {
    use anyhow::{ensure, Context};
    use std::io::Write;
    let file = dir.join(if cfg!(windows) {
        "device.dpapi"
    } else {
        "device.pk8"
    });
    let generate = || -> Result<Vec<u8>> {
        if let Some(key) = old {
            return Ok(key.to_vec());
        }
        Ok(Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| anyhow!("기기 키를 생성할 수 없습니다."))?
            .as_ref()
            .to_vec())
    };
    if native
        && cfg!(any(windows, target_os = "macos"))
        && location.is_none_or(|l| l == "vault")
        && !file.exists()
    {
        let vault = || -> Result<Vec<u8>> {
            let account = crate::package::sha256(dir.to_string_lossy().as_bytes())?;
            let entry = keyring::Entry::new("com.vdibridge.desktop", &account)?;
            match entry.get_secret() {
                Ok(key) => {
                    ensure!(
                        old.is_none_or(|v| v == key),
                        "기존 기기 키와 보안 저장소가 다릅니다."
                    );
                    Ok(key)
                }
                Err(keyring::Error::NoEntry) if location.is_none() => {
                    let k = generate()?;
                    entry.set_secret(&k)?;
                    ensure!(
                        entry.get_secret()? == k,
                        "기기 키 저장을 확인할 수 없습니다."
                    );
                    Ok(k)
                }
                Err(e) => Err(e.into()),
            }
        };
        match vault() {
            Ok(k) => return Ok((k, "vault".into())),
            Err(e) if location.is_some() => return Err(e.context("OS 보안 저장소를 여세요.")),
            Err(_) => {}
        }
    }
    ensure!(
        location != Some("vault"),
        "OS 보안 저장소의 기기 키를 확인하세요."
    );
    if !file.exists() {
        ensure!(
            location.is_none(),
            "보관된 개인키가 없습니다. 백업에서 복원하세요."
        );
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        let bytes = generate()?;
        #[cfg(windows)]
        let bytes = crate::windows_key::transform(&bytes, true)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(&file)?;
    }
    let meta = std::fs::symlink_metadata(&file)?;
    ensure!(
        meta.is_file() && meta.len() < 16384,
        "기기 키 파일을 확인하세요."
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            meta.permissions().mode() & 0o077 == 0,
            "기기 키 파일 권한을 0600으로 설정하세요."
        );
    }
    let k = std::fs::read(file).context("기기 개인키를 열 수 없습니다.")?;
    #[cfg(windows)]
    let k = crate::windows_key::transform(&k, false)?;
    ensure!(
        old.is_none_or(|v| v == k),
        "기존 기기 키와 키 파일이 다릅니다."
    );
    Ok((k, if cfg!(windows) { "dpapi" } else { "file" }.into()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn role_survives_restart() {
        let dir = std::env::temp_dir().join(format!("vdibridge-role-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let store = Store::open(&dir).unwrap();
        assert_eq!(store.role().unwrap(), Role::Work);
        store.set_role(Role::Relay).unwrap();
        drop(store);
        assert_eq!(Store::open(&dir).unwrap().role().unwrap(), Role::Relay);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
#[test]
fn migrates_legacy_sqlite_key_without_changing_device() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let id = hex::encode(
        Ed25519KeyPair::from_pkcs8(bytes.as_ref())
            .unwrap()
            .public_key()
            .as_ref(),
    );
    let db = Connection::open(dir.path().join("state.sqlite3"))?;
    db.execute_batch("CREATE TABLE identity(id INTEGER PRIMARY KEY,signing_key BLOB NOT NULL)")?;
    db.execute("INSERT INTO identity VALUES(1,?)", [bytes.as_ref()])?;
    drop(db);
    let s = Store::open(dir.path())?;
    assert_eq!(s.device()?, id);
    assert_eq!(
        s.db()?
            .query_row("SELECT count(*) FROM identity", [], |r| r
                .get::<_, usize>(0))?,
        0
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(dir.path().join("device.pk8"))?
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
    drop(s);
    assert_eq!(Store::open(dir.path())?.device()?, id);
    Ok(())
}
