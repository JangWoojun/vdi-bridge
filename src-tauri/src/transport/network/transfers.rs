use super::*;

impl Network {
    pub(super) fn register(
        &self,
        id: &str,
        peer: &str,
        dir: &str,
        entries: &[Entry],
        src: &str,
        policy: Policy,
    ) -> Result<()> {
        ensure!(uuid(id), "전송 ID를 확인하세요.");
        let status = if dir == "in" { "pending" } else { "queued" };
        let data = serde_json::to_string(entries)?;
        ensure!(data.len() < CONTROL, "파일 목록이 너무 큽니다.");
        let db = self.store.db()?;
        let old: Option<(String, String, String)> = db
            .query_row(
                "SELECT peer,direction,manifest FROM transfers WHERE id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((p, d, m)) = old {
            ensure!(
                p == peer && d == dir && m == data,
                "기존 전송의 기기, 경로 또는 원본 해시가 달라졌습니다. 새 전송을 시작하세요."
            );
        } else {
            let pending:i64=db.query_row("SELECT count(*) FROM transfers WHERE status NOT IN ('complete','rejected','cancelled')",[],|r|r.get(0))?;
            ensure!(
                pending < 64,
                "진행 중인 전송이 많습니다. 먼저 기존 전송을 정리하세요."
            );
            db.execute("INSERT INTO transfers(id,peer,direction,manifest,source,status,policy,updated) VALUES(?,?,?,?,?,?,?,?)",params![id,peer,dir,data,src,status,serde_json::to_string(&policy)?,now()])?;
        }
        drop(db);
        self.changed();
        Ok(())
    }
    pub(super) fn status(&self, id: &str) -> Result<String> {
        Ok(self
            .store
            .db()?
            .query_row("SELECT status FROM transfers WHERE id=?", [id], |r| {
                r.get(0)
            })?)
    }
    pub(super) fn job(
        &self,
        id: &str,
        peer: &str,
        stop: Arc<AtomicBool>,
        total: u64,
    ) -> Result<Job<'_>> {
        ensure!(
            self.running.lock().unwrap().insert(id.into()),
            "이미 진행 중인 전송입니다."
        );
        Ok(Job {
            net: self,
            id: id.into(),
            peer: peer.into(),
            stop,
            last: Instant::now() - Duration::from_secs(1),
            done: 0,
            total,
        })
    }
    pub fn decide(&self, id: &str, accept: bool, policy: Policy) -> Result<()> {
        ensure!(self.store.db()?.execute("UPDATE transfers SET status=?,policy=?,updated=? WHERE id=? AND direction='in' AND status='pending'",params![if accept{"approved"}else{"rejected"},serde_json::to_string(&policy)?,now(),id])?==1,"수락 대기 중인 요청을 선택하세요.");
        self.log(
            id,
            if accept {
                "수신 수락"
            } else {
                "수신 거절"
            },
        )
    }
    pub fn cancel(&self, id: &str) -> Result<()> {
        let changed = self.store.db()?.execute(
            "UPDATE transfers SET status='cancelled',updated=? WHERE id=? AND status NOT IN ('complete','rejected','cancelled')",
            params![now(), id],
        )?;
        ensure!(changed == 1, "취소할 수 있는 전송을 선택하세요.");
        self.log(id, "전송 취소")
    }
    pub fn queue(&self, peer: &str, paths: &[PathBuf]) -> Result<String> {
        self.address(peer)?;
        let sources = files::selected(paths, &self.store.1)?;
        let id = uuid::Uuid::new_v4().to_string();
        self.register(
            &id,
            peer,
            "out",
            &[],
            &serde_json::to_string(&sources)?,
            Policy::Skip,
        )?;
        Ok(id)
    }
    pub fn queue_download(
        &self,
        peer: &str,
        share: &str,
        path: &str,
        policy: Policy,
    ) -> Result<String> {
        self.address(peer)?;
        ensure!(
            uuid(share) && crate::package::valid_path(path),
            "공유 파일 경로를 확인하세요."
        );
        let id = uuid::Uuid::new_v4().to_string();
        self.register(
            &id,
            peer,
            "download",
            &[],
            &serde_json::to_string(&(share, path))?,
            policy,
        )?;
        Ok(id)
    }
    pub fn retry(&self, id: &str) -> Result<()> {
        let _guard = crate::retention::guard(&self.store, "maintenance.lock", false)?;
        let (peer, dir, src, stored, status): (String, String, String, String, String) =
            self.store.db()?.query_row(
                "SELECT peer,direction,source,manifest,status FROM transfers WHERE id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        ensure!(
            status != "rejected" && status != "complete",
            "이미 끝난 전송입니다."
        );
        if dir == "in" {
            ensure!(status != "pending", "먼저 수락 여부를 선택하세요.");
            self.set_status(id, "approved", "")?;
            return Ok(());
        }
        let mut job = self.job(id, &peer, Default::default(), 0)?;
        self.set_status(id, "active", "")?;
        let result = (|| -> Result<()> {
            let sources: Sources = if dir == "out" {
                serde_json::from_str(&src)?
            } else {
                Sources::new()
            };
            let local = if dir == "out" {
                Some(files::manifest(&sources, &self.excludes()?, &mut || {
                    job.tick(0)
                })?)
            } else {
                None
            };
            let mut w = self.connect(&peer)?;
            let entries = if let Some(entries) = local {
                entries
            } else {
                let (share, path) = serde_json::from_str(&src)?;
                put(
                    &mut w,
                    &Request::Download {
                        id: id.into(),
                        share,
                        path,
                    },
                )?;
                let (response, entries): (String, Vec<Entry>) = ready(&mut w, || job.tick(0))?;
                ensure!(response == id, "다운로드 전송 ID가 다릅니다.");
                entries
            };
            job.total = files::validate(&entries)?;
            let data = serde_json::to_string(&entries)?;
            ensure!(
                stored == "[]" || stored == data,
                "원본 파일이 바뀌었습니다. 새 전송으로 보내세요."
            );
            self.store.db()?.execute(
                "UPDATE transfers SET manifest=? WHERE id=?",
                params![data, id],
            )?;
            self.changed();
            if dir == "out" {
                put(
                    &mut w,
                    &Request::Offer {
                        id: id.into(),
                        entries: entries.clone(),
                    },
                )?;
                loop {
                    job.tick(0)?;
                    let state = reply::<String>(&mut w)?;
                    if state == "ready" {
                        break;
                    }
                    if matches!(state.as_str(), "rejected" | "cancelled") {
                        self.set_status(id, &state, "")?;
                        anyhow::bail!("상대 기기가 전송을 거절하거나 취소했습니다.");
                    }
                    ensure!(state == "pending", "수신 상태를 확인하세요.");
                }
                send_files(&mut w, &sources, &entries, &mut |n| job.tick(n))?;
                reply::<()>(&mut w)?;
            } else {
                self.receive_files(&mut w, &entries, &mut job)?;
            }
            Ok(())
        })();
        self.finish(id, &result)?;
        result
    }
    fn set_status(&self, id: &str, status: &str, detail: &str) -> Result<()> {
        self.store.db()?.execute(
            "UPDATE transfers SET status=?,detail=?,updated=? WHERE id=?",
            params![status, detail, now(), id],
        )?;
        self.changed();
        Ok(())
    }
    fn finish(&self, id: &str, result: &Result<()>) -> Result<()> {
        match result {
            Ok(()) => {
                self.set_status(id, "complete", "")?;
                self.log(id, "파일 전송 완료")
            }
            Err(e) => {
                if !matches!(self.status(id)?.as_str(), "cancelled" | "rejected") {
                    self.set_status(id, "interrupted", &e.to_string())?;
                }
                self.log(id, "파일 전송 중단")
            }
        }
    }
    pub(super) fn receiving(&self, w: &mut Wire, entries: &[Entry], job: &mut Job) -> Result<()> {
        let id = job.id.clone();
        let st = self.status(&id)?;
        ensure!(
            matches!(
                st.as_str(),
                "approved" | "active" | "interrupted" | "complete"
            ),
            "수신 승인이 필요합니다."
        );
        self.set_status(&id, "active", "")?;
        let result = self.receive_files(w, entries, job);
        self.finish(&id, &result)?;
        result?;
        ok(w, ())
    }
    fn published(&self, id: &str, idx: usize, name: &str, skipped: bool) -> Result<()> {
        let mut db = self.store.db()?;
        let tx = db.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO completed_files VALUES(?,?,?)",
            params![id, idx, name],
        )?;
        if skipped {
            tx.execute(
                "INSERT OR IGNORE INTO skipped_files VALUES(?,?)",
                params![id, idx],
            )?;
        }
        tx.execute(
            "DELETE FROM publishing WHERE id=? AND idx=?",
            params![id, idx],
        )?;
        tx.commit()?;
        Ok(())
    }
    fn receive_files(&self, w: &mut Wire, entries: &[Entry], job: &mut Job) -> Result<()> {
        let _writer = crate::retention::guard(&self.store, "inbox.lock", true)?;
        let id = &job.id.clone();
        let policy: String =
            self.store
                .db()?
                .query_row("SELECT policy FROM transfers WHERE id=?", [id], |r| {
                    r.get(0)
                })?;
        let policy = serde_json::from_str(&policy)?;
        self.store.db()?.execute("INSERT OR IGNORE INTO transfer_location SELECT ?,COALESCE((SELECT value FROM preferences WHERE name='storage'),?)",params![id,self.store.1.to_str()])?;
        let storage = self.store.storage_root(Some(id))?;
        let inbox = files::root(&storage.join("inbox"))?;
        let parts = files::root(&storage.join("parts"))?;
        let cap: u64 =
            self.store
                .db()?
                .query_row("SELECT bytes FROM retention WHERE id=1", [], |r| r.get(0))?;
        ensure!(
            job.total <= cap,
            "전송이 보관 용량 한도를 넘습니다. 설정을 확인하세요."
        );
        let mut usage = crate::retention::used(&storage.join("inbox"))?
            + crate::retention::used(&storage.join("parts"))?;
        for (idx, e) in entries.iter().enumerate() {
            job.tick(0)?;
            let Some(hash) = &e.hash else {
                files::directory(&inbox, &e.path)?;
                continue;
            };
            let name = format!("{id}-{idx}.part");
            let intent: Option<(String, bool)> = self
                .store
                .db()?
                .query_row(
                    "SELECT name,skipped FROM publishing WHERE id=? AND idx=?",
                    params![id, idx],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((target, skipped)) = intent {
                let (parent, _) = files::parent(&inbox, &e.path, false)?;
                let mut last = Instant::now();
                let verified = if skipped {
                    true
                } else if parent.try_exists(&target)? {
                    let mut f = files::regular(&parent, &target)?;
                    f.metadata()?.len() == e.size
                        && hex::encode(
                            files::hash_reader(&mut f, e.size, &mut || {
                                job.tick(0)?;
                                heartbeat(w, &mut last)
                            })?
                            .finalize(),
                        ) == *hash
                } else {
                    false
                };
                if verified {
                    if parts.try_exists(&name)? {
                        parts.remove_file(&name)?;
                    }
                    self.published(id, idx, &target, skipped)?;
                } else {
                    ensure!(parts.try_exists(&name)?,"완료 직전 파일이 변경되었습니다. 받은 편지함을 확인한 뒤 새 전송으로 받으세요.");
                }
            }
            let done = self.store.db()?.query_row(
                "SELECT EXISTS(SELECT 1 FROM completed_files WHERE id=? AND idx=?)",
                params![id, idx],
                |r| r.get(0),
            )?;
            if done {
                ok(
                    w,
                    Resume {
                        offset: e.size,
                        prefix: hash.clone(),
                        done: true,
                    },
                )?;
                job.tick(e.size)?;
                continue;
            }
            let mut last = Instant::now();
            let (mut f, offset, mut h) = files::part(&parts, &name, e.size, &mut || {
                job.tick(0)?;
                heartbeat(w, &mut last)
            })?;
            usage += e.size - offset;
            ensure!(
                usage <= cap,
                "받은 편지함이 보관 한도를 넘습니다. 보관 항목을 정리하세요."
            );
            ensure!(
                fs2::available_space(&storage)? >= e.size - offset + (8 << 20),
                "받은 편지함의 빈 공간이 부족합니다."
            );
            ok(
                w,
                Resume {
                    offset,
                    prefix: hex::encode(h.clone().finalize()),
                    done: false,
                },
            )?;
            ensure!(
                ready::<bool>(w, || job.tick(0))?,
                "원본 해시를 확인할 수 없습니다."
            );
            job.tick(offset)?;
            let mut left = e.size - offset;
            let mut buf = vec![0; CHUNK];
            while left > 0 {
                let n = left.min(CHUNK as u64) as usize;
                let mut checksum = [0; 32];
                w.read_exact(&mut checksum)?;
                w.read_exact(&mut buf[..n])?;
                ensure!(
                    Sha256::digest(&buf[..n])[..] == checksum,
                    "조각 해시가 다릅니다."
                );
                job.tick(n as u64)?;
                f.write_all(&buf[..n])?;
                h.update(&buf[..n]);
                left -= n as u64;
            }
            ensure!(
                hex::encode(h.finalize()) == *hash,
                "전체 파일 해시가 다릅니다."
            );
            reply::<()>(w)?;
            job.tick(0)?;
            f.sync_all()?;
            drop(f);
            let (dest, skipped) =
                files::publish(&parts, &name, &inbox, &e.path, policy, |target, skip| {
                    self.store.db()?.execute(
                        "INSERT OR REPLACE INTO publishing VALUES(?,?,?,?)",
                        params![id, idx, target, skip],
                    )?;
                    Ok(())
                })?;
            self.published(id, idx, &dest, skipped)?;
        }
        Ok(())
    }
}
pub(super) fn send_files(
    w: &mut Wire,
    s: &Sources,
    entries: &[Entry],
    progress: &mut impl FnMut(u64) -> Result<()>,
) -> Result<()> {
    let mut buf = vec![0; CHUNK];
    for e in entries {
        let Some(hash) = &e.hash else { continue };
        let resume: Resume = ready(w, || progress(0))?;
        ensure!(
            resume.offset <= e.size
                && (resume.offset == e.size || resume.offset.is_multiple_of(CHUNK as u64)),
            "이어받기 위치가 잘못되었습니다."
        );
        let (d, n) = files::source(s, &e.path)?;
        let mut f = files::regular(&d, &n)?;
        ensure!(
            f.metadata()?.len() == e.size,
            "원본 파일 크기가 바뀌었습니다."
        );
        if resume.done {
            ensure!(
                resume.offset == e.size && resume.prefix == *hash,
                "완료된 파일 해시가 다릅니다."
            );
            progress(e.size)?;
            continue;
        }
        let mut last = Instant::now();
        let mut h = files::hash_reader(&mut f, resume.offset, &mut || {
            progress(0)?;
            heartbeat(w, &mut last)
        })?;
        ensure!(
            hex::encode(h.clone().finalize()) == resume.prefix,
            "이어받을 조각과 원본 해시가 다릅니다."
        );
        progress(resume.offset)?;
        ok(w, true)?;
        let mut left = e.size - resume.offset;
        while left > 0 {
            let n = left.min(CHUNK as u64) as usize;
            f.read_exact(&mut buf[..n])?;
            h.update(&buf[..n]);
            progress(n as u64)?;
            w.write_all(&Sha256::digest(&buf[..n]))?;
            w.write_all(&buf[..n])?;
            left -= n as u64;
        }
        ensure!(
            hex::encode(h.finalize()) == *hash,
            "전송 중 원본이 바뀌었습니다."
        );
        ensure!(
            f.metadata()?.len() == e.size,
            "전송 중 원본 크기가 달라졌습니다."
        );
        ok(w, ())?;
    }
    Ok(())
}
