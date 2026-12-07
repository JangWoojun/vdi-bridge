use crate::{retention::guard, state::Store, transport::files};
use anyhow::{ensure, Context, Result};
use rusqlite::OptionalExtension;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
impl Store {
    pub fn storage_root(&self, id: Option<&str>) -> Result<PathBuf> {
        let db = self.db()?;
        let path: Option<String> = if let Some(id) = id {
            db.query_row("SELECT root FROM transfer_location WHERE id=?", [id], |r| {
                r.get(0)
            })
            .optional()?
        } else {
            db.query_row(
                "SELECT value FROM preferences WHERE name='storage'",
                [],
                |r| r.get(0),
            )
            .optional()?
        };
        drop(db);
        let p = path.map(PathBuf::from).unwrap_or_else(|| self.1.clone());
        self.validate_storage(&p)?;
        Ok(p)
    }
    pub fn validate_storage(&self, p: &Path) -> Result<()> {
        if p != self.1 {
            let dir = files::root(p)?;
            let mut text = String::new();
            files::regular(&dir, ".vdibridge-owner")?
                .take(65)
                .read_to_string(&mut text)?;
            ensure!(text == self.device()?, "저장 폴더의 기기 ID를 확인하세요.");
        }
        Ok(())
    }
    pub fn choose_storage(&self, parent: &Path) -> Result<()> {
        let _guard = guard(self, "maintenance.lock", true)?;
        let parent = dunce::canonicalize(parent)?;
        let root = parent.join("VdiBridge Inbox");
        ensure!(
            !root.starts_with(&self.1)
                && !self.1.starts_with(&root)
                && !parent.ancestors().any(|p| p.join(".git").exists()),
            "프로젝트와 앱 데이터 폴더 바깥을 선택하세요."
        );
        let shared: Vec<String> = self
            .db()?
            .prepare("SELECT root FROM shares")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ensure!(
            !shared
                .iter()
                .any(|p| root.starts_with(p) || Path::new(p).starts_with(&root)),
            "공개한 폴더 바깥을 선택하세요."
        );
        files::root(&parent)?;
        if root.try_exists()? {
            let known: bool = self.db()?.query_row(
                "SELECT EXISTS(SELECT 1 FROM storage_roots WHERE root=?)",
                [root.to_str()],
                |r| r.get(0),
            )?;
            ensure!(
                known,
                "같은 이름의 폴더가 있습니다. 다른 저장 위치를 선택하세요."
            );
        } else {
            let tmp = tempfile::tempdir_in(&parent)?;
            let mut marker = fs::File::create_new(tmp.path().join(".vdibridge-owner"))?;
            marker.write_all(self.device()?.as_bytes())?;
            marker.sync_all()?;
            for n in ["parts", "inbox"] {
                fs::create_dir(tmp.path().join(n))?;
            }
            // create_dir reserves this name without replacing an existing user directory.
            let builder = fs::DirBuilder::new();
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut b = builder;
                b.mode(0o700);
                b
            };
            builder.create(&root)?;
            for n in ["parts", "inbox", ".vdibridge-owner"] {
                fs::rename(tmp.path().join(n), root.join(n))?;
            }
        }
        self.validate_storage(&root)?;
        let p = root.to_str().context("저장 경로를 읽을 수 없습니다.")?;
        let mut db = self.db()?;
        let tx = db.transaction()?;
        tx.execute("INSERT OR IGNORE INTO storage_roots VALUES(?)", [p])?;
        tx.execute(
            "INSERT OR REPLACE INTO preferences VALUES('storage',?)",
            [p],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn storage_roots(&self) -> Result<Vec<PathBuf>> {
        let mut roots = vec![self.1.clone()];
        let db = self.db()?;
        let mut q = db.prepare("SELECT root FROM storage_roots")?;
        for p in q.query_map([], |r| r.get::<_, String>(0))? {
            roots.push(PathBuf::from(p?));
        }
        Ok(roots)
    }
}
