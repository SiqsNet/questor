//! Podpisane aktualizacje portable Windows; kanał HTTP nigdy nie steruje ścieżką instalacji.
mod model;
mod install;
#[cfg(test)] mod tests;
use model::*;
use serde::{Deserialize, Serialize};
use std::{path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};
use tauri::{Emitter, Manager};

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Status {
    pub phase: String, pub current_release: String, pub available_release: Option<String>,
    pub message: String, pub notes: String, pub downloaded: u64, pub total: u64,
    pub changed_files: usize, pub checked_at: Option<String>, pub endpoint: String,
}
#[derive(Clone)]
struct Verified { catalog: Catalog, raw: Vec<u8>, signature: String }
struct Inner { status: Status, verified: Option<Verified>, stage: Option<PathBuf> }
pub struct Service { inner: Mutex<Inner>, working: AtomicBool, base: String, home: PathBuf, root: PathBuf }
struct Operation<'a>(&'a AtomicBool);
impl Drop for Operation<'_> { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }
type U<'a> = tauri::State<'a, Arc<Service>>;

impl Service {
    pub fn new(home: PathBuf, root: PathBuf) -> Self { Self::at(home, root, BASE_URL.into()) }
    fn at(home: PathBuf, root: PathBuf, base: String) -> Self {
        let mut message = String::new();
        if let Ok(bytes) = std::fs::read(home.join("last-result.json")) {
            if let Ok(result) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if result["ok"] == false { message = result["message"].as_str().unwrap_or("Poprzednia aktualizacja nie powiodła się; przywrócono pliki").into(); }
            }
        }
        let service = Self { inner: Mutex::new(Inner { status: Status { phase: if cfg!(windows) {"idle"} else {"unsupported"}.into(), current_release: release_id(), available_release: None,
            message, notes: String::new(), downloaded: 0, total: 0, changed_files: 0, checked_at: None, endpoint: base.clone() }, verified: None, stage: None }), working: AtomicBool::new(false), base, home, root }
        ; if cfg!(windows) || cfg!(test) { service.restore_pending(PUBLIC_KEY); } service
    }
    fn restore_pending(&self, key: &str) {
        let load = || -> Result<(Verified, PathBuf), String> {
            let value: serde_json::Value = serde_json::from_slice(&std::fs::read(self.home.join("pending-update.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            let name = value["stage"].as_str().ok_or("Brak katalogu aktualizacji")?;
            if !name.starts_with("download-") || relative(name)?.components().count() != 1 { return Err("Błędny katalog pobranych plików".into()); }
            let stage = safe_join(&self.home, name)?;
            let manifest = stage.join("update.json");
            if std::fs::metadata(&manifest).map_err(|e| e.to_string())?.len() > MAX_MANIFEST as u64 { return Err("Manifest ponad limit".into()); }
            let raw = std::fs::read(manifest).map_err(|e| e.to_string())?;
            let signature = std::fs::read_to_string(stage.join("update.sig")).map_err(|e| e.to_string())?;
            let catalog = verify(&raw, &signature, key)?;
            if catalog.build <= build_id() || catalog.schema < crate::migrations::CURRENT { return Err("Pobrane wydanie nie jest nowsze".into()); }
            for file in &catalog.files {
                if !check_file(&safe_join(&self.root, &file.path)?, file) && !check_file(&safe_join(&stage.join("payload"), &file.path)?, file) {
                    return Err("Pobrane pliki wymagają ponownego sprawdzenia".into());
                }
            }
            Ok((Verified {catalog, raw, signature}, stage))
        };
        if let Ok((verified, stage)) = load() {
            let mut inner = self.inner.lock().unwrap();
            inner.status.phase = "ready".into(); inner.status.available_release = Some(verified.catalog.release.clone());
            inner.status.notes = verified.catalog.notes.clone(); if inner.status.message.is_empty() {inner.status.message = "Wcześniej pobrana aktualizacja jest gotowa do instalacji".into();}
            inner.verified = Some(verified); inner.stage = Some(stage);
        }
    }
    fn enter(&self) -> Result<Operation<'_>, String> {
        self.working.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).map_err(|_| "Trwa już operacja aktualizacji")?;
        Ok(Operation(&self.working))
    }
    pub fn status(&self) -> Status { self.inner.lock().unwrap_or_else(|e| e.into_inner()).status.clone() }
    fn change(&self, app: Option<&tauri::AppHandle>, update: impl FnOnce(&mut Status)) {
        let status = { let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner()); update(&mut inner.status); inner.status.clone() };
        if let Some(app) = app { let _ = app.emit("update_status", status); }
    }
    fn failed(&self, app: Option<&tauri::AppHandle>, error: &str) {
        self.change(app, |s| { s.phase = "error".into(); s.message = crate::store::redact(error); });
    }
    fn client(&self) -> Result<reqwest::Client, String> {
        let base = reqwest::Url::parse(&self.base).map_err(|_| "Błędny adres kanału aktualizacji")?;
        if base.scheme() != "https" && !(cfg!(test) && base.host_str() == Some("127.0.0.1")) { return Err("Aktualizacje wymagają HTTPS".into()); }
        let builder = reqwest::Client::builder();
        #[cfg(test)] let builder = if base.host_str() == Some("127.0.0.1") { builder.no_proxy() } else { builder };
        builder.connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none()).user_agent(concat!("Quaestor/", env!("CARGO_PKG_VERSION")))
            .build().map_err(|e| e.to_string())
    }
    async fn bytes(&self, client: &reqwest::Client, relative: &str, cap: usize) -> Result<Vec<u8>, String> {
        let mut response = client.get(format!("{}{relative}", self.base)).header("Cache-Control", "no-cache").send().await.map_err(|e| format!("Nie można połączyć się z serwerem aktualizacji: {e}"))?;
        if !response.status().is_success() { return Err(format!("Serwer aktualizacji zwrócił HTTP {} dla {relative}", response.status().as_u16())); }
        if response.content_length().is_some_and(|n| n > cap as u64) { return Err("Odpowiedź serwera aktualizacji jest zbyt duża".into()); }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            if bytes.len().saturating_add(chunk.len()) > cap { return Err("Odpowiedź serwera aktualizacji jest zbyt duża".into()); }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
    async fn check_inner(&self, app: Option<&tauri::AppHandle>, key: &str) -> Result<(), String> {
        let client = self.client()?;
        let bytes = self.bytes(&client, "version.txt", 200).await?;
        let version = std::str::from_utf8(&bytes).map_err(|_| "version.txt musi być tekstem UTF-8")?.trim().trim_start_matches('\u{feff}');
        if !valid_release(version) { return Err("version.txt zawiera nieprawidłowy identyfikator wydania".into()); }
        if version == release_id() {
            let mut inner = self.inner.lock().unwrap(); inner.verified = None; inner.stage = None;
            drop(inner); self.change(app, |s| {s.phase = "current".into(); s.available_release = None; s.message.clear();}); return Ok(());
        }
        let raw = self.bytes(&client, "update.json", MAX_MANIFEST).await?;
        let sig = self.bytes(&client, "update.sig", 512).await?;
        let signature = String::from_utf8(sig).map_err(|_| "Nieprawidłowy podpis")?;
        let catalog = verify(&raw, &signature, key)?;
        if catalog.release != version { return Err("version.txt i podpisany manifest wskazują różne wydania; spróbuj później".into()); }
        if catalog.build <= build_id() || catalog.schema < crate::migrations::CURRENT {
            self.change(app, |s| { s.phase = "current".into(); s.message = "Serwer zawiera to samo lub starsze wydanie; pominięto downgrade".into(); s.available_release = None; }); return Ok(());
        }
        let changed: Vec<_> = catalog.files.iter().filter(|f| !safe_join(&self.root, &f.path).is_ok_and(|p| check_file(&p, f))).collect();
        let total = changed.iter().map(|f| f.size).sum(); let count = changed.len();
        let release = catalog.release.clone(); let notes = catalog.notes.clone();
        let mut inner = self.inner.lock().unwrap(); inner.verified = Some(Verified { catalog, raw, signature }); inner.stage = None; drop(inner);
        self.change(app, |s| {s.phase = "available".into(); s.available_release = Some(release); s.notes = notes; s.total = total; s.changed_files = count; s.downloaded = 0; s.message.clear();}); Ok(())
    }
    pub async fn check(&self, app: Option<&tauri::AppHandle>) -> Result<Status, String> {
        let _operation = self.enter()?;
        if self.status().phase == "ready" { return Ok(self.status()); }
        self.change(app, |s| {s.phase = "checking".into(); s.message.clear(); s.checked_at = Some(crate::store::now());});
        if let Err(error) = self.check_inner(app, PUBLIC_KEY).await { self.failed(app, &error); }
        Ok(self.status())
    }
    async fn download_inner(&self, app: Option<&tauri::AppHandle>) -> Result<(), String> {
        let verified = self.inner.lock().unwrap().verified.clone().ok_or("Najpierw sprawdź dostępność aktualizacji")?;
        let client = self.client()?;
        std::fs::create_dir_all(&self.home).map_err(|e| e.to_string())?;
        let stage = self.home.join(format!("download-{}", crate::store::id()));
        std::fs::create_dir(&stage).map_err(|e| e.to_string())?;
        std::fs::write(stage.join("update.json"), &verified.raw).map_err(|e| e.to_string())?;
        std::fs::write(stage.join("update.sig"), &verified.signature).map_err(|e| e.to_string())?;
        let payload = stage.join("payload"); std::fs::create_dir(&payload).map_err(|e| e.to_string())?;
        let changed: Vec<_> = verified.catalog.files.iter().filter(|f| !safe_join(&self.root, &f.path).is_ok_and(|p| check_file(&p, f))).collect();
        let total = changed.iter().map(|f| f.size).sum();
        self.change(app, |s| {s.phase = "downloading".into(); s.total = total; s.changed_files = changed.len(); s.downloaded = 0; s.message.clear();});
        use std::io::Write;
        let mut downloaded = 0u64; let mut last_emit = std::time::Instant::now();
        for file in changed {
            let path = safe_join(&payload, &file.path)?;
            std::fs::create_dir_all(path.parent().ok_or("Brak katalogu")?).map_err(|e| e.to_string())?;
            let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
            let mut response = client.get(format!("{}{}", self.base, file.url)).send().await.map_err(|e| e.to_string())?;
            if !response.status().is_success() { return Err(format!("HTTP {} przy pobieraniu {}", response.status().as_u16(), file.path)); }
            if response.content_length().is_some_and(|n| n != file.size) { return Err(format!("Niezgodny rozmiar {}", file.path)); }
            let mut size = 0u64;
            while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
                size += chunk.len() as u64; if size > file.size { return Err("Pobierany plik przekroczył zadeklarowany rozmiar".into()); }
                output.write_all(&chunk).map_err(|e| e.to_string())?;
                downloaded += chunk.len() as u64;
                if downloaded == total || last_emit.elapsed() >= Duration::from_millis(100) {
                    self.change(app, |s| s.downloaded = downloaded); last_emit = std::time::Instant::now();
                }
            }
            output.sync_all().map_err(|e| e.to_string())?; drop(output);
            if !check_file(&path, file) { return Err(format!("Niezgodna suma SHA256 pliku {} — instalacja zablokowana", file.path)); }
        }
        let marker = serde_json::json!({"stage":stage.file_name().and_then(|s|s.to_str()).ok_or("Brak katalogu pobrania")?});
        std::fs::write(self.home.join("pending-update.tmp"), marker.to_string()).map_err(|e|e.to_string())?;
        std::fs::rename(self.home.join("pending-update.tmp"), self.home.join("pending-update.json")).map_err(|e|e.to_string())?;
        self.inner.lock().unwrap().stage = Some(stage);
        self.change(app, |s| {s.phase = "ready".into(); s.message = "Pliki zweryfikowane. Zakończ zadania i zamknij terminale, aby zainstalować.".into();}); Ok(())
    }
    pub async fn download(&self, app: Option<&tauri::AppHandle>) -> Result<Status, String> {
        let _operation = self.enter()?;
        if self.status().phase == "ready" { return Ok(self.status()); }
        if let Err(error) = self.download_inner(app).await { self.failed(app, &error); }
        Ok(self.status())
    }
}

pub fn start(app: &tauri::AppHandle, db: &Path) -> Result<(), String> {
    let root = std::env::current_exe().map_err(|e| e.to_string())?.parent().ok_or("Brak katalogu aplikacji")?.canonicalize().map_err(|e| e.to_string())?;
    let service = Arc::new(Service::new(db.parent().ok_or("Brak katalogu profilu")?.join("Updates"), root));
    app.manage(service.clone());
    if let Ok(token) = std::env::var("QUAESTOR_UPDATE_ACK") {
        let state = app.state::<Arc<crate::store::AppState>>().inner().clone();
        let service = service.clone(); let app = app.clone();
        service.working.store(true, Ordering::SeqCst);
        service.change(Some(&app), |s| {s.phase = "installing".into();s.message = "Sprawdzanie uruchomienia nowej wersji; zadania chwilowo wstrzymane".into();});
        tauri::async_runtime::spawn(async move {
            for _ in 0..200 {
                if install::committed(&service.home, &token, std::process::id()) {
                    state.runtime.updating.store(false, Ordering::SeqCst); service.working.store(false, Ordering::SeqCst);
                    service.change(Some(&app), |s| {s.phase = "current".into();s.available_release = None;s.message.clear();}); return;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            service.failed(Some(&app), "Instalator nie potwierdził zakończenia. Zadania wstrzymano; uruchom aplikację ponownie i sprawdź wynik aktualizacji.");
        });
    }
    #[cfg(windows)] { let app = app.clone(); tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(15)).await;
        loop {
            if let Ok(status) = service.check(Some(&app)).await {
                if status.phase == "available" { let _ = service.download(Some(&app)).await; }
            }
            tokio::time::sleep(Duration::from_secs(4 * 3600)).await;
        }
    }); }
    Ok(())
}
#[tauri::command] pub fn updates_status(service: U<'_>) -> Status { service.status() }
#[tauri::command] pub fn updates_confirm_ready(state: tauri::State<'_, Arc<crate::store::AppState>>) -> Result<(), String> { install::acknowledge(Path::new(&state.db_path)) }
#[tauri::command] pub async fn updates_check(service: U<'_>, app: tauri::AppHandle) -> Result<Status, String> { service.check(Some(&app)).await }
#[tauri::command] pub async fn updates_download(service: U<'_>, app: tauri::AppHandle) -> Result<Status, String> { service.download(Some(&app)).await }
#[tauri::command] pub fn updates_install(service: U<'_>, state: tauri::State<'_, Arc<crate::store::AppState>>, app: tauri::AppHandle) -> Result<(), String> {
    install::launch(&service, &state, &app)
}
pub fn cli() -> Option<i32> { install::cli() }
