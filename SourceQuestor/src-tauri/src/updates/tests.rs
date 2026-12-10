use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{rand::SystemRandom, signature::{Ed25519KeyPair, KeyPair}};
use std::{collections::HashMap, io::{Read, Write}, net::TcpListener, sync::atomic::AtomicBool, thread};

fn key() -> Ed25519KeyPair { Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap().as_ref()).unwrap() }
fn file(name: &str, data: &[u8], release: &str) -> model::File {
    model::File { path: name.into(), size: data.len() as u64, sha256: hex(ring::digest::digest(&ring::digest::SHA256, data).as_ref()), url: format!("files/{release}/{name}") }
}
fn catalog() -> Catalog {
    let build = build_id() + 1000; let version = env!("CARGO_PKG_VERSION").to_string(); let release = format!("{version}+{build}");
    Catalog { format: 1, release: release.clone(), version, build, platform: "windows-x86_64".into(), schema: crate::migrations::CURRENT, notes: "Przykładowe wydanie".into(), files: vec![file("Quaestor.exe", b"NEW", &release), file("README.md", b"UNCHANGED", &release)] }
}
fn signed(catalog: &Catalog, key: &Ed25519KeyPair) -> (Vec<u8>, String, String) {
    let raw = serde_json::to_vec(catalog).unwrap(); let signature = STANDARD.encode(key.sign(&raw).as_ref());
    (raw, signature, STANDARD.encode(key.public_key().as_ref()))
}
fn write(root: &Path, name: &str, data: &[u8]) { let path = root.join(relative(name).unwrap()); std::fs::create_dir_all(path.parent().unwrap()).unwrap(); std::fs::write(path, data).unwrap(); }

#[test] fn signed_catalog_rejects_tampering_unknown_fields_wrong_key_and_wrong_signature() {
    let c = catalog(); let k = key(); let (raw, signature, public) = signed(&c, &k);
    assert_eq!(verify(&raw, &signature, &public).unwrap().release, c.release);
    let mut changed = raw.clone(); changed[8] ^= 1; assert!(verify(&changed, &signature, &public).is_err());
    assert!(verify(&raw, &signature, &STANDARD.encode(key().public_key().as_ref())).is_err());
    assert!(verify(&raw, "invalid", &public).is_err());
    let mut value = serde_json::to_value(c).unwrap(); value["execute"] = serde_json::json!("powershell");
    let raw = serde_json::to_vec(&value).unwrap(); let signature = STANDARD.encode(k.sign(&raw).as_ref());
    assert!(verify(&raw, &signature, &public).is_err(), "podpis nie zezwala na nieznane pola poleceń");
}
#[test] fn validates_platform_full_inventory_limits_case_duplicates_and_paths() {
    for bad in ["../Quaestor.exe", "docs/../../file", "C:/file", "/file", "docs\\file", "docs/a:stream", "docs/CON.txt", "docs/file.", "docs//file", "docs/%2e%2e/file"] { assert!(relative(bad).is_err(), "{bad}"); }
    let c = catalog(); assert!(validate(&c).is_ok());
    let mut bad = c.clone(); bad.platform = "linux-x86_64".into(); assert!(validate(&bad).is_err());
    let mut bad = c.clone(); bad.files.push(file("readme.MD", b"data", &bad.release)); assert!(validate(&bad).is_err());
    let mut bad = c.clone(); bad.files[1].path = "Quaestor.sqlite3".into(); assert!(validate(&bad).is_err());
    let mut bad = c.clone(); bad.files[0].size = MAX_FILE + 1; assert!(validate(&bad).is_err());
    let mut bad = c.clone(); bad.files.remove(0); assert!(validate(&bad).is_err());
    let mut bad = c.clone(); bad.files[0].url = "https://attacker.example/file".into(); assert!(validate(&bad).is_err());
    let mut bad = c; bad.release.push_str("-other"); assert!(validate(&bad).is_err());
}
#[test] fn applies_only_changed_owned_files_and_rolls_back_to_exact_previous_bytes() {
    let root = tempfile::tempdir().unwrap(); let payload = tempfile::tempdir().unwrap(); let c = catalog();
    write(root.path(), "Quaestor.exe", b"OLD"); write(root.path(), "README.md", b"UNCHANGED"); write(root.path(), "custom-notes.txt", b"USER");
    write(payload.path(), "Quaestor.exe", b"NEW");
    install::regression::rollback(root.path(), payload.path(), &c).unwrap();
    assert_eq!(std::fs::read(root.path().join("Quaestor.exe")).unwrap(), b"OLD");
    install::regression::apply(root.path(), payload.path(), &c).unwrap();
    assert_eq!(std::fs::read(root.path().join("Quaestor.exe")).unwrap(), b"NEW");
    assert_eq!(std::fs::read(root.path().join("custom-notes.txt")).unwrap(), b"USER");
}
#[test] fn validates_entire_staged_batch_before_any_change_and_rolls_back_partial_failure() {
    let root = tempfile::tempdir().unwrap(); let payload = tempfile::tempdir().unwrap(); let mut c = catalog();
    write(root.path(), "Quaestor.exe", b"OLD"); write(root.path(), "README.md", b"UNCHANGED");
    write(payload.path(), "Quaestor.exe", b"CORRUPT");
    assert!(install::regression::apply(root.path(), payload.path(), &c).is_err());
    assert_eq!(std::fs::read(root.path().join("Quaestor.exe")).unwrap(), b"OLD");
    write(payload.path(), "Quaestor.exe", b"NEW"); write(root.path(), "docs", b"BLOCKED PARENT");
    c.files.push(file("docs/nested.md", b"DOC", &c.release)); write(payload.path(), "docs/nested.md", b"DOC");
    assert!(install::regression::apply(root.path(), payload.path(), &c).is_err());
    assert_eq!(std::fs::read(root.path().join("Quaestor.exe")).unwrap(), b"OLD", "pierwsza podmiana cofnięta po awarii drugiej");
    assert_eq!(std::fs::read(root.path().join("docs")).unwrap(), b"BLOCKED PARENT");
}

struct Server { base: String, responses: Arc<Mutex<HashMap<String, (u16, Vec<u8>)>>>, requests: Arc<Mutex<Vec<String>>>, stop: Arc<AtomicBool>, handle: Option<thread::JoinHandle<()>> }
impl Server {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap(); listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let responses: Arc<Mutex<HashMap<String, (u16, Vec<u8>)>>> = Arc::new(Mutex::new(HashMap::new()));
        let requests = Arc::new(Mutex::new(Vec::new())); let stop = Arc::new(AtomicBool::new(false));
        let (r, q, s) = (responses.clone(), requests.clone(), stop.clone());
        let handle = thread::spawn(move || { while !s.load(Ordering::SeqCst) {
            if let Ok((mut stream, _)) = listener.accept() {
                stream.set_read_timeout(Some(Duration::from_secs(15))).unwrap(); let mut data = Vec::new(); let mut buffer = [0u8; 2048];
                while data.len() < 8192 && !data.windows(4).any(|w|w==b"\r\n\r\n") {
                    let n = stream.read(&mut buffer).unwrap_or(0); if n == 0 {break;} data.extend_from_slice(&buffer[..n]);
                }
                let request = String::from_utf8_lossy(&data);
                let name = request.split_whitespace().nth(1).unwrap_or("/").to_string(); q.lock().unwrap().push(name.clone());
                let (code, bytes) = r.lock().unwrap().get(&name).cloned().unwrap_or((404, Vec::new()));
                let _ = write!(stream, "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()); let _ = stream.write_all(&bytes);
            } else { thread::sleep(Duration::from_millis(2)); }
        } });
        Self { base, responses, requests, stop, handle: Some(handle) }
    }
    fn publish(&self, c: &Catalog, k: &Ed25519KeyPair) -> String {
        let (raw, signature, public) = signed(c, k); let mut r = self.responses.lock().unwrap();
        r.insert("/version.txt".into(), (200, c.release.as_bytes().to_vec())); r.insert("/update.json".into(), (200, raw)); r.insert("/update.sig".into(), (200, signature.into_bytes()));
        for f in &c.files { r.insert(format!("/{}", f.url), (200, if f.path == "Quaestor.exe" {b"NEW".to_vec()} else {b"UNCHANGED".to_vec()})); }
        public
    }
}
impl Drop for Server { fn drop(&mut self) { self.stop.store(true, Ordering::SeqCst); if let Some(h) = self.handle.take() { h.join().unwrap(); } } }

#[tokio::test] async fn checks_version_first_downloads_only_changed_files_and_restores_pending_state() {
    let server = Server::new(); let c = catalog(); let public = server.publish(&c, &key());
    let temp = tempfile::tempdir().unwrap(); let root = temp.path().join("app"); let home = temp.path().join("Updates");
    write(&root, "Quaestor.exe", b"OLD"); write(&root, "README.md", b"UNCHANGED");
    let service = Service::at(home.clone(), root.clone(), server.base.clone());
    let checked = service.check_inner(None, &public).await;
    assert!(checked.is_ok(), "{checked:?}; requests={:?}", server.requests.lock().unwrap());
    assert_eq!(service.status().changed_files, 1); assert_eq!(service.status().total, 3);
    let downloaded = service.download_inner(None).await;
    assert!(downloaded.is_ok(), "{downloaded:?}; requests={:?}", server.requests.lock().unwrap());
    assert_eq!(service.status().phase, "ready");
    assert!(!server.requests.lock().unwrap().iter().any(|p| p.ends_with("/README.md")), "nie pobiera identycznego pliku");
    let stage = service.inner.lock().unwrap().stage.clone().unwrap();
    assert_eq!(std::fs::read(stage.join("payload/Quaestor.exe")).unwrap(), b"NEW");
    let restored = Service::at(home.clone(), root.clone(), server.base.clone()); restored.restore_pending(&public); assert_eq!(restored.status().phase, "ready");
    std::fs::write(stage.join("payload/Quaestor.exe"), b"BAD").unwrap();
    let tampered = Service::at(home, root, server.base.clone()); tampered.restore_pending(&public); assert_ne!(tampered.status().phase, "ready");
}
#[tokio::test] async fn rejects_bad_signature_mismatched_marker_corrupt_download_and_http_error() {
    let server = Server::new(); let c = catalog(); let public = server.publish(&c, &key()); let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("app"); write(&root, "Quaestor.exe", b"OLD"); write(&root, "README.md", b"UNCHANGED");
    let service = Service::at(temp.path().join("Updates"), root.clone(), server.base.clone());
    assert!(service.check_inner(None, &STANDARD.encode(key().public_key().as_ref())).await.is_err());
    server.responses.lock().unwrap().insert("/version.txt".into(), (200, b"different-release".to_vec()));
    assert!(service.check_inner(None, &public).await.is_err());
    server.responses.lock().unwrap().insert("/version.txt".into(), (200, c.release.as_bytes().to_vec()));
    service.check_inner(None, &public).await.unwrap();
    server.responses.lock().unwrap().insert(format!("/{}", c.files[0].url), (200, b"BAD".to_vec()));
    assert!(service.download_inner(None).await.is_err()); assert_ne!(service.status().phase, "ready");
    assert_eq!(std::fs::read(root.join("Quaestor.exe")).unwrap(), b"OLD");
    server.responses.lock().unwrap().insert("/version.txt".into(), (404, Vec::new())); assert!(service.check_inner(None, &public).await.unwrap_err().contains("404"));
}
#[tokio::test] async fn same_release_does_not_fetch_manifest_and_older_signed_build_is_not_installed() {
    let server = Server::new(); let temp = tempfile::tempdir().unwrap(); let service = Service::at(temp.path().join("Updates"), temp.path().join("app"), server.base.clone());
    server.responses.lock().unwrap().insert("/version.txt".into(), (200, release_id().into_bytes()));
    service.check_inner(None, "not-needed").await.unwrap(); assert_eq!(service.status().phase, "current"); assert_eq!(server.requests.lock().unwrap().len(), 1);
    let mut c = catalog(); c.build = build_id() - 1; c.release = format!("{}+{}", c.version, c.build); for f in &mut c.files {f.url = format!("files/{}/{}", c.release, f.path);}
    let public = server.publish(&c, &key()); service.check_inner(None, &public).await.unwrap(); assert_eq!(service.status().phase, "current"); assert!(service.status().available_release.is_none());
}
#[test] fn pending_approvals_block_install_and_update_flag_blocks_new_background_work() {
    let temp = tempfile::tempdir().unwrap(); let state = Arc::new(crate::store::AppState::open(&temp.path().join("test.sqlite3")).unwrap());
    install::idle(&state).unwrap();
    let conv = state.create_with_provider("openai").unwrap(); let conv = conv["id"].as_str().unwrap();
    state.with_db(|db| db.execute("INSERT INTO runtime_tasks(id,conversation_id,mode,title,status,created_at,updated_at) VALUES('U',?1,'foreground','test','waiting_approval',?2,?2)", rusqlite::params![conv, crate::store::now()])).unwrap();
    assert!(install::idle(&state).is_err());
    state.with_db(|db| db.execute("DELETE FROM runtime_tasks", [])).unwrap();
    state.runtime.updating.store(true, Ordering::SeqCst);
    assert!(crate::task_runtime::start_background(state.clone(), conv, "Analiza", None).unwrap_err().contains("aktualizacji"));
    assert_eq!(state.with_read(|db| db.query_row("SELECT count(*) FROM runtime_tasks", [], |r| r.get::<_,i64>(0))).unwrap(), 0);
}

#[test] fn commit_confirmation_requires_exact_release_pid_and_uuid() {
    let home = tempfile::tempdir().unwrap(); let token = crate::store::id(); let path = home.path().join(format!("committed-{token}.json"));
    let value = serde_json::json!({"pid":42,"release":release_id()}); std::fs::write(&path, value.to_string()).unwrap();
    assert!(install::committed(home.path(), &token, 42));
    assert!(!install::committed(home.path(), &token, 43));
    assert!(!install::committed(home.path(), "../bad", 42));
    std::fs::write(path, r#"{"pid":42,"release":"other"}"#).unwrap();
    assert!(!install::committed(home.path(), &token, 42));
}
