use super::*;
use tempfile::TempDir;
struct Lab {
    tmp: TempDir,
    a: Network,
    b: Network,
    aid: String,
    bid: String,
}
impl Lab {
    fn new() -> Result<Self> {
        let tmp = TempDir::new()?;
        let make = |n: &str| -> Result<Network> {
            let p = tmp.path().join(n);
            fs::create_dir(&p)?;
            Network::new(Store::open(&p)?, Arc::new(|_| {}))
        };
        let a = make("A")?;
        let b = make("B")?;
        let aid = a.store.device()?;
        let bid = b.store.device()?;
        assert!(a.listening().is_none());
        assert!(a.start("0.0.0.0:0").is_err());
        assert!(a.start("[::]:0").is_err());
        let aa = a.start("127.0.0.1:0")?;
        let ba = b.start("127.0.0.1:0")?;
        assert_eq!(Network::probe(&ba)?, bid);
        assert!(a.pair(&ba, &bid, &tls::fingerprint(&aid)?).is_err());
        a.pair(&ba, &bid, &tls::fingerprint(&bid)?)?;
        b.pair(&aa, &aid, &tls::fingerprint(&aid)?)?;
        Ok(Self {
            tmp,
            a,
            b,
            aid,
            bid,
        })
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        self.a.stop();
        self.b.stop();
    }
}
fn wait(mut f: impl FnMut() -> bool) -> Result<()> {
    let t = Instant::now();
    while !f() {
        ensure!(t.elapsed() < Duration::from_secs(15), "상태 변경 시간 초과");
        thread::sleep(Duration::from_millis(15));
    }
    Ok(())
}
fn transfer(
    from: &Network,
    to: &Network,
    path: &Path,
    policy: Policy,
    accept: bool,
) -> Result<String> {
    let id = from.queue(&to.store.device()?, &[path.into()])?;
    let (n, j) = (from.clone(), id.clone());
    let task = thread::spawn(move || n.retry(&j));
    wait(|| to.status(&id).as_deref().is_ok_and(|v| v == "pending"))?;
    to.decide(&id, accept, policy)?;
    let res = task.join().unwrap();
    if accept {
        res?
    } else {
        assert!(res.is_err());
    }
    Ok(id)
}
#[test]
fn tls_pins_private_bind_and_revocation() -> Result<()> {
    let l = Lab::new()?;
    l.a.ping(&l.bid)?;
    let addr = l.b.listening().unwrap();
    assert!(tls::connect(&addr, Some(l.aid.clone())).is_err());
    let mut held = l.a.connect(&l.bid)?;
    l.b.unpair(&l.aid)?;
    let _ = put(&mut held, &Request::Shares);
    assert!(reply::<Value>(&mut held).is_err());
    for req in [
        Request::Packet { size: 1 },
        Request::Offer {
            id: uuid::Uuid::new_v4().to_string(),
            entries: vec![],
        },
        Request::Shares,
        Request::Download {
            id: uuid::Uuid::new_v4().to_string(),
            share: "x".into(),
            path: "a".into(),
        },
    ] {
        let (mut w, _) = tls::connect(&addr, Some(l.bid.clone()))?;
        let sig = l.a.store.sign(&tls::challenge(&w)?);
        put(
            &mut w,
            &Hello::Authenticate {
                device: l.aid.clone(),
                signature: sig,
            },
        )?;
        assert!(reply::<()>(&mut w).is_err());
        let _ = put(&mut w, &req);
        assert!(reply::<Value>(&mut w).is_err());
    }
    assert!(!tls::private("100.63.255.255".parse()?));
    assert!(tls::private("100.64.0.0".parse()?));
    assert!(tls::private("100.127.255.255".parse()?));
    assert!(!tls::private("100.128.0.0".parse()?));
    Ok(())
}
#[test]
fn streamed_nested_bidirectional_and_collision_policies() -> Result<()> {
    let l = Lab::new()?;
    let folder = l.tmp.path().join("자료 묶음");
    fs::create_dir_all(folder.join("첫 폴더/빈 폴더"))?;
    let path = folder.join("첫 폴더/big.bin");
    let mut f = fs::File::create(&path)?;
    let buf = vec![83; CHUNK];
    for _ in 0..128 {
        f.write_all(&buf)?;
    }
    drop(f);
    transfer(&l.a, &l.b, &folder, Policy::Skip, true)?;
    let received = l.b.store.1.join("inbox/자료 묶음/첫 폴더/big.bin");
    assert!(received.with_file_name("빈 폴더").is_dir());
    let hash = |p: &Path| -> Result<_> {
        let mut f = fs::File::open(p)?;
        let size = f.metadata()?.len();
        Ok(files::hash_reader(&mut f, size, &mut || Ok(()))?.finalize())
    };
    assert_eq!(hash(&path)?, hash(&received)?);
    let reverse = l.tmp.path().join("역방향");
    fs::create_dir(&reverse)?;
    fs::copy(&received, reverse.join("자료.bin"))?;
    transfer(&l.b, &l.a, &reverse, Policy::Skip, true)?;
    assert_eq!(
        hash(&path)?,
        hash(&l.a.store.1.join("inbox/역방향/자료.bin"))?
    );
    let plain = l.tmp.path().join("notes.txt");
    fs::write(&plain, "fresh")?;
    let out = l.b.store.1.join("inbox/notes.txt");
    fs::write(&out, "keep")?;
    transfer(&l.a, &l.b, &plain, Policy::Skip, true)?;
    assert_eq!(fs::read_to_string(&out)?, "keep");
    transfer(&l.a, &l.b, &plain, Policy::Rename, true)?;
    assert_eq!(
        fs::read_to_string(out.with_file_name("notes (1).txt"))?,
        "fresh"
    );
    transfer(&l.a, &l.b, &plain, Policy::Overwrite, true)?;
    assert_eq!(fs::read_to_string(&out)?, "fresh");
    fs::write(&plain, "denied")?;
    let id = transfer(&l.a, &l.b, &plain, Policy::Overwrite, false)?;
    assert_eq!(l.b.status(&id)?, "rejected");
    assert_eq!(l.a.status(&id)?, "rejected");
    assert_eq!(fs::read_to_string(&out)?, "fresh");
    Ok(())
}
#[test]
fn readonly_share_download_and_path_boundaries() -> Result<()> {
    let l = Lab::new()?;
    let dir = l.tmp.path().join("공유");
    fs::create_dir(&dir)?;
    fs::write(dir.join("메모"), "ok")?;
    l.b.add_share(&dir)?;
    let shares = l.a.remote(&l.bid, "", "", 0)?;
    let id = shares[0][0].as_str().unwrap();
    assert_eq!(shares[0][1], "공유");
    assert_eq!(l.a.remote(&l.bid, id, "", 0)?[0][0], "메모");
    fs::write(dir.join("secrets.key"), "private")?;
    assert_eq!(l.a.remote(&l.bid, id, "", 0)?.as_array().unwrap().len(), 1);
    let denied =
        l.a.queue_download(&l.bid, id, "secrets.key", Policy::Skip)?;
    assert!(l.a.retry(&denied).is_err());
    let dl = l.a.queue_download(&l.bid, id, "메모", Policy::Skip)?;
    l.a.retry(&dl)?;
    assert_eq!(fs::read_to_string(l.a.store.1.join("inbox/메모"))?, "ok");
    for path in [
        "../secret",
        "/outside",
        "NUL.txt",
        "bad.",
        "LPT9",
        "sub/.git/config",
    ] {
        assert!(l.a.remote(&l.bid, id, path, 0).is_err());
        assert!(l.a.queue_download(&l.bid, id, path, Policy::Skip).is_err());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(l.tmp.path(), dir.join("outside"))?;
        assert!(l.a.remote(&l.bid, id, "outside", 0).is_err());
        let id =
            l.a.queue_download(&l.bid, id, "outside/B/state.sqlite3", Policy::Skip)?;
        assert!(l.a.retry(&id).is_err());
    }
    let mut w = l.a.connect(&l.bid)?;
    put(&mut w, &json!({"Delete":{"share":id,"path":"메모"}}))?;
    assert!(reply::<()>(&mut w).is_err());
    assert!(dir.join("메모").exists());
    Ok(())
}
#[test]
fn interrupted_socket_validates_prefix_and_source_before_resume() -> Result<()> {
    let l = Lab::new()?;
    let buf = vec![77; CHUNK];
    let p = l.tmp.path().join("resume.bin");
    let mut f = fs::File::create(&p)?;
    for _ in 0..5 {
        f.write_all(&buf)?;
    }
    drop(f);
    let id = l.a.queue(&l.bid, std::slice::from_ref(&p))?;
    let sources = files::selected(std::slice::from_ref(&p), &l.a.store.1)?;
    let entries = files::manifest(&sources, &[], &mut || Ok(()))?;
    l.a.store.db()?.execute(
        "UPDATE transfers SET manifest=? WHERE id=?",
        params![serde_json::to_string(&entries)?, id],
    )?;
    let offer = |entries: Vec<Entry>| -> Result<Paired> {
        let mut w = l.a.connect(&l.bid)?;
        put(
            &mut w,
            &Request::Offer {
                id: id.clone(),
                entries,
            },
        )?;
        Ok(w)
    };
    let mut w = offer(entries.clone())?;
    assert_eq!(reply::<String>(&mut w)?, "pending");
    l.b.decide(&id, true, Policy::Skip)?;
    while reply::<String>(&mut w)? == "pending" {}
    assert_eq!(reply::<Resume>(&mut w)?.offset, 0);
    ok(&mut w, true)?;
    w.write_all(&Sha256::digest(&buf))?;
    w.write_all(&buf)?;
    w.flush()?;
    drop(w);
    wait(|| l.b.status(&id).is_ok_and(|s| s == "interrupted"))?;
    let part = l.b.store.1.join("parts").join(format!("{id}-0.part"));
    assert_eq!(fs::metadata(&part)?.len(), CHUNK as u64);
    fs::write(&p, "changed")?;
    assert!(l.a.retry(&id).is_err());
    let different = files::manifest(&sources, &[], &mut || Ok(()))?;
    assert!(reply::<Value>(&mut *offer(different)?).is_err());
    assert_eq!(fs::metadata(&part)?.len(), CHUNK as u64);
    let mut f = fs::File::create(&p)?;
    for _ in 0..5 {
        f.write_all(&buf)?;
    }
    drop(f);
    let mut w = offer(entries.clone())?;
    assert_eq!(reply::<String>(&mut w)?, "ready");
    let r: Resume = reply(&mut w)?;
    assert_eq!(r.offset, CHUNK as u64);
    assert_eq!(r.prefix, hex::encode(Sha256::digest(&buf)));
    l.b.cancel(&id)?;
    drop(w);
    wait(|| !l.b.running.lock().unwrap().contains(&id))?;
    assert_eq!(l.b.status(&id)?, "cancelled");
    l.b.retry(&id)?;
    l.a.retry(&id)?;
    assert_eq!(
        fs::read(l.b.store.1.join("inbox/resume.bin"))?,
        fs::read(&p)?
    );
    assert!(!part.exists());
    assert!(l.b.cancel(&id).is_err());
    assert!(l.b.cancel(&uuid::Uuid::new_v4().to_string()).is_err());
    assert_eq!(l.b.status(&id)?, "complete");
    Ok(())
}

#[test]
fn malformed_metadata_chunk_hash_and_quota_leave_inbox_intact() -> Result<()> {
    let l = Lab::new()?;
    let entry = |p: &str| Entry {
        path: p.into(),
        size: 1,
        hash: Some(hex::encode(Sha256::digest([1]))),
    };
    for names in [
        vec!["A", "a"],
        vec!["가", "가"],
        vec!["valid/CON.txt"],
        vec!["../x"],
        vec!["/abs"],
    ] {
        let id = uuid::Uuid::new_v4().to_string();
        let mut w = l.a.connect(&l.bid)?;
        put(
            &mut w,
            &Request::Offer {
                id: id.clone(),
                entries: names.into_iter().map(entry).collect(),
            },
        )?;
        assert!(reply::<Value>(&mut w).is_err());
        assert!(l.b.status(&id).is_err());
    }
    for corrupt_chunk in [false, true] {
        let id = uuid::Uuid::new_v4().to_string();
        let mut w = l.a.connect(&l.bid)?;
        put(
            &mut w,
            &Request::Offer {
                id: id.clone(),
                entries: vec![entry("result")],
            },
        )?;
        assert_eq!(reply::<String>(&mut w)?, "pending");
        l.b.decide(&id, true, Policy::Skip)?;
        while reply::<String>(&mut w)? == "pending" {}
        let _: Resume = reply(&mut w)?;
        ok(&mut w, true)?;
        w.write_all(&Sha256::digest([if corrupt_chunk { 1 } else { 2 }]))?;
        w.write_all(&[2])?;
        w.flush()?;
        assert!(reply::<()>(&mut w).is_err());
        assert!(!l.b.store.1.join("inbox/result").exists());
    }
    crate::retention::settings(&l.b.store, 1, 1 << 20)?;
    let p = l.tmp.path().join("oversize");
    fs::File::create(&p)?.set_len((1 << 20) + 1)?;
    assert!(transfer(&l.a, &l.b, &p, Policy::Skip, true).is_err());
    assert!(!l.b.store.1.join("inbox/oversize").exists());
    Ok(())
}
#[test]
fn shared_download_resumes_into_selected_storage_after_restart() -> Result<()> {
    let l = Lab::new()?;
    let sources = l.tmp.path().join("source");
    let dst = l.tmp.path().join("destination");
    fs::create_dir(&sources)?;
    fs::create_dir(&dst)?;
    l.a.store.choose_storage(&dst)?;
    let root = l.a.store.storage_root(None)?;
    assert_ne!(root, l.a.store.1);
    let buf = vec![41; CHUNK * 4];
    fs::write(sources.join("document"), &buf)?;
    l.b.add_share(&sources)?;
    let share = l.b.shares(false)?[0].0.clone();
    let id =
        l.a.queue_download(&l.bid, &share, "document", Policy::Skip)?;
    let mut w = l.a.connect(&l.bid)?;
    put(
        &mut w,
        &Request::Download {
            id: id.clone(),
            share,
            path: "document".into(),
        },
    )?;
    let (response, entries): (String, Vec<Entry>) = ready(&mut w, || Ok(()))?;
    assert_eq!(response, id);
    l.a.store.db()?.execute(
        "UPDATE transfers SET manifest=? WHERE id=?",
        params![serde_json::to_string(&entries)?, id],
    )?;
    l.a.store.db()?.execute(
        "INSERT INTO transfer_location VALUES(?,?)",
        params![id, root.to_str()],
    )?;
    ok(
        &mut w,
        Resume {
            offset: 0,
            prefix: hex::encode(Sha256::digest([])),
            done: false,
        },
    )?;
    assert!(ready::<bool>(&mut w, || Ok(()))?);
    let mut checksum = [0; 32];
    w.read_exact(&mut checksum)?;
    let mut first = vec![0; CHUNK];
    w.read_exact(&mut first)?;
    assert_eq!(checksum[..], Sha256::digest(&first)[..]);
    drop(w);
    fs::write(root.join("parts").join(format!("{id}-0.part")), &first)?;
    let reopened = Store::open(&l.a.store.1)?;
    assert_eq!(reopened.storage_root(Some(&id))?, root);
    l.a.retry(&id)?;
    assert_eq!(fs::read(root.join("inbox/document"))?, buf);
    Ok(())
}

#[test]
fn multiple_selections_recover_published_rename_without_duplicate() -> Result<()> {
    let l = Lab::new()?;
    let paths = [l.tmp.path().join("a.txt"), l.tmp.path().join("b.txt")];
    fs::write(&paths[0], "new")?;
    fs::write(&paths[1], "second")?;
    let inbox = l.b.store.1.join("inbox");
    fs::write(inbox.join("a.txt"), "keep")?;
    let id = l.a.queue(&l.bid, &paths)?;
    let a = l.a.clone();
    let j = id.clone();
    let worker = thread::spawn(move || a.retry(&j));
    wait(|| l.b.status(&id).is_ok_and(|s| s == "pending"))?;
    l.b.decide(&id, true, Policy::Rename)?;
    worker.join().unwrap()?;
    assert_eq!(fs::read(inbox.join("b.txt"))?, b"second");
    assert_eq!(fs::read(inbox.join("a (1).txt"))?, b"new");
    // Model termination after the atomic publish and before its SQLite acknowledgement.
    {
        let mut db = l.b.store.db()?;
        let tx = db.transaction()?;
        tx.execute("DELETE FROM completed_files WHERE id=? AND idx=0", [&id])?;
        tx.execute("INSERT INTO publishing VALUES(?,0,'a (1).txt',0)", [&id])?;
        tx.execute(
            "UPDATE transfers SET status='interrupted' WHERE id=?",
            [&id],
        )?;
        tx.commit()?;
    }
    l.a.store.db()?.execute(
        "UPDATE transfers SET status='interrupted' WHERE id=?",
        [&id],
    )?;
    l.a.retry(&id)?;
    assert_eq!(fs::read_dir(inbox)?.count(), 3);
    assert_eq!(l.b.status(&id)?, "complete");
    Ok(())
}

#[test]
fn invite_roundtrip_and_live_identity_mismatch() -> Result<()> {
    use crate::transport::discovery::{invite, Invite};
    let l = Lab::new()?;
    let addr = l.b.listening().unwrap();
    assert!(invite(None, &l.bid)?.is_none());
    let text = invite(Some(&addr), &l.bid)?.unwrap();
    let parsed = serde_json::to_value(Invite::parse(&text)?)?;
    assert_eq!(parsed["device"], Network::probe(&addr)?);
    assert_eq!(parsed["fingerprint"], tls::fingerprint(&l.bid)?);
    assert_eq!(parsed["address"], addr);
    for invalid in [
        text.replace(&addr, "8.8.8.8:47321"),
        text.replace(&addr, "0.0.0.0:47321"),
        text.replace(&addr, "demo.ts.net:0"),
        text.replace("PAIR/1", "PAIR/2"),
        text.replace(&l.bid, &l.aid),
        format!("{text}\n"),
        format!("{text} device={}", l.bid),
    ] {
        assert!(Invite::parse(&invalid).is_err());
    }
    l.a.unpair(&l.bid)?;
    let wrong = "c".repeat(64);
    let wrong_fp = tls::fingerprint(&wrong)?;
    let different = invite(Some(&addr), &wrong)?.unwrap();
    Invite::parse(&different)?;
    assert!(l.a.pair(&addr, &wrong, &wrong_fp).is_err());
    assert!(l.a.address(&wrong).is_err());
    assert!(l.a.address(&l.bid).is_err());
    Ok(())
}

#[test]
fn saved_listener_restarts_only_for_relay_role() -> Result<()> {
    let tmp = TempDir::new()?;
    let store = Store::open(tmp.path())?;
    let save = || -> Result<()> {
        store.db()?.execute(
            "INSERT OR REPLACE INTO preferences VALUES('host_listener','127.0.0.1:0')",
            [],
        )?;
        Ok(())
    };
    save()?;
    assert!(Network::new(store.clone(), Arc::new(|_| {}))?
        .listening()
        .is_none());
    store.set_role(Role::Relay).map_err(anyhow::Error::msg)?;
    save()?;
    let net = Network::new(store.clone(), Arc::new(|_| {}))?;
    assert!(net.listening().is_some());
    net.stop();
    Ok(())
}
