use super::{model::*, Service};
use serde::{Deserialize, Serialize};
use std::{path::{Path, PathBuf}, process::{Child, Command}, time::{Duration, Instant}};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub root: PathBuf, pub stage: PathBuf, pub home: PathBuf, pub db: PathBuf,
    pub database_backup: PathBuf, pub parent_pid: u32, pub token: String,
}
fn io(error: std::io::Error) -> String { error.to_string() }
fn hidden(command: &mut Command) {
    #[cfg(windows)] { use std::os::windows::process::CommandExt; command.creation_flags(0x08000000); }
    #[cfg(not(windows))] let _ = command;
}
pub(super) fn idle(state: &crate::store::AppState) -> Result<(), String> {
    if state.ssh_terminal.has_sessions()? { return Err("Zamknij połączone terminale SSH i lokalne przed aktualizacją. Pobieranie może działać w tle.".into()); }
    if state.browser.has_process() { return Err("Zamknij przeglądarkę agenta w panelu Przeglądarka przed aktualizacją".into()); }
    let busy: bool = state.with_read(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM runtime_tasks WHERE status IN ('running','steering','cancelling','queued','waiting_approval')) OR EXISTS(SELECT 1 FROM tool_runs WHERE status IN ('running','pending_approval')) OR EXISTS(SELECT 1 FROM app_actions WHERE status IN ('running','pending_approval')) OR EXISTS(SELECT 1 FROM debates WHERE status IN ('running','queued')) OR EXISTS(SELECT 1 FROM scheduled_jobs WHERE status='running')", [], |r| r.get(0)))?;
    if busy { return Err("Zakończ zadania i rozstrzygnij oczekujące zgody przed restartem w celu aktualizacji".into()); }
    Ok(())
}
pub(super) fn launch(service: &Service, state: &crate::store::AppState, app: &tauri::AppHandle) -> Result<(), String> {
    if !cfg!(windows) { return Err("Aktualizacja portable jest dostępna na Windows".into()); }
    let _operation = service.enter()?;
    let _gate = state.runtime.boundary.lock().map_err(|_| "Blokada zadań")?;
    let active = state.active.lock().map_err(|_| "Blokada aktywnego zadania")?;
    if active.is_some() { return Err("Agent nadal pracuje — aktualizacja poczeka na jego zakończenie".into()); }
    idle(state)?;
    let stage = {
        let inner = service.inner.lock().unwrap();
        if inner.status.phase != "ready" { return Err("Najpierw pobierz i zweryfikuj aktualizację".into()); }
        inner.stage.clone().ok_or("Brak pobranych plików")?
    };
    let db = PathBuf::from(&state.db_path);
    let backup = state.with_db(|connection| crate::backup::create(connection, &db, "przed-aktualizacja")
        .map_err(rusqlite::Error::InvalidParameterName))?;
    let plan = Plan { root: service.root.clone(), stage: stage.clone(), home: service.home.clone(), db: db.clone(),
        database_backup: crate::backup::backups_dir(&db).join(backup.name), parent_pid: std::process::id(), token: crate::store::id() };
    let helper = stage.join("Quaestor.Update.exe");
    std::fs::copy(std::env::current_exe().map_err(io)?, &helper).map_err(|e| format!("Nie można przygotować procesu aktualizacji: {e}"))?;
    let plan_path = stage.join("plan.json");
    std::fs::write(&plan_path, serde_json::to_vec(&plan).map_err(|e| e.to_string())?).map_err(io)?;
    let mut command = Command::new(&helper); command.arg("--apply-update").arg(&plan_path).current_dir(&stage); hidden(&mut command);
    state.runtime.updating.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Err(error) = command.spawn() {
        state.runtime.updating.store(false, std::sync::atomic::Ordering::SeqCst);
        return Err(format!("Nie można uruchomić instalacji: {error}"));
    }
    service.change(Some(app), |s| {s.phase = "installing".into(); s.message = "Uruchamianie ponowne po aktualizacji".into();});
    // Flaga pozostaje ustawiona aż do wyjścia — harmonogram nie uruchomi nowego zadania.
    app.exit(0); drop(active); Ok(())
}

struct Transaction { root: PathBuf, work: PathBuf, applied: Vec<(String, bool)> }
impl Transaction {
    fn rollback(&mut self) -> Result<(), String> {
        let mut errors = Vec::new();
        for (name, existed) in self.applied.iter().rev() {
            let target = safe_join(&self.root, name)?;
            let backup = safe_join(&self.work.join("backup"), name)?;
            let result = if *existed {
                if target.exists() { std::fs::remove_file(&target).and_then(|_| std::fs::rename(&backup, &target)) }
                else { std::fs::rename(&backup, &target) }
            } else { std::fs::remove_file(&target) };
            if let Err(error) = result { errors.push(format!("{name}: {error}")); }
        }
        if errors.is_empty() { self.applied.clear(); Ok(()) } else { Err(format!("Niepełne przywrócenie plików: {}. Kopia pozostaje w {}", errors.join("; "), self.work.display())) }
    }
}
fn replace(target: &Path, new: &Path, backup: &Path) -> Result<(), String> {
    if !target.exists() { return std::fs::rename(new, target).map_err(io); }
    #[cfg(windows)] {
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
        let (target_w, new_w, backup_w) = (wide(target), wide(new), wide(backup));
        let result = unsafe { windows_sys::Win32::Storage::FileSystem::ReplaceFileW(target_w.as_ptr(), new_w.as_ptr(), backup_w.as_ptr(), 0, std::ptr::null(), std::ptr::null()) };
        if result == 0 {
            let error = std::io::Error::last_os_error();
            // ReplaceFileW może zgłosić błąd po utworzeniu kopii. Odtwórz także tę pozycję,
            // zanim zewnętrzny rollback cofnie wcześniejsze pliki partii.
            if backup.exists() {
                if target.exists() { std::fs::remove_file(target).map_err(io)?; }
                std::fs::rename(backup, target).map_err(|restore| format!("{error}; nie przywrócono {}: {restore}", backup.display()))?;
            }
            return Err(error.to_string());
        } Ok(())
    }
    #[cfg(not(windows))] {
        std::fs::rename(target, backup).map_err(io)?;
        if let Err(error) = std::fs::rename(new, target) { let _ = std::fs::rename(backup, target); return Err(io(error)); } Ok(())
    }
}
fn apply_files(root: &Path, payload: &Path, catalog: &Catalog) -> Result<Transaction, String> {
    let work = root.join(format!(".quaestor-update-{}", crate::store::id()));
    std::fs::create_dir(&work).map_err(|e| format!("Brak prawa zapisu w katalogu aplikacji: {e}"))?;
    let mut transaction = Transaction { root: root.into(), work, applied: Vec::new() };
    // Cała partia sprawdzona i skopiowana na ten sam wolumin przed pierwszą podmianą.
    let mut changes = Vec::new();
    for file in &catalog.files {
        let target = safe_join(root, &file.path)?;
        if check_file(&target, file) { continue; }
        let source = safe_join(payload, &file.path)?;
        if !check_file(&source, file) { return Err(format!("Brak poprawnego pobranego pliku {}", file.path)); }
        let prepared = safe_join(&transaction.work.join("new"), &file.path)?;
        std::fs::create_dir_all(prepared.parent().ok_or("Brak katalogu pliku")?).map_err(io)?;
        std::fs::copy(&source, &prepared).map_err(io)?;
        if !check_file(&prepared, file) { return Err("Nie udało się potwierdzić lokalnej kopii pliku".into()); }
        changes.push((file.path.clone(), prepared));
    }
    let result = (|| {
        for (name, prepared) in changes {
            let target = safe_join(root, &name)?;
            let backup = safe_join(&transaction.work.join("backup"), &name)?;
            std::fs::create_dir_all(target.parent().ok_or("Brak katalogu")?).map_err(io)?;
            std::fs::create_dir_all(backup.parent().ok_or("Brak katalogu kopii")?).map_err(io)?;
            let existed = target.exists();
            // Nie przerywaj klientów MCP ani procesów blokujących plik. Krótko poczekaj, potem rollback.
            let deadline = Instant::now() + Duration::from_secs(if cfg!(test) {0} else {15});
            loop { match replace(&target, &prepared, &backup) {
                Ok(()) => break,
                Err(error) if Instant::now() >= deadline => return Err(format!("Nie można podmienić {name}: {error}. Zamknij procesy korzystające z plików aplikacji (np. adapter MCP).")),
                Err(_) => std::thread::sleep(Duration::from_millis(300)),
            } }
            transaction.applied.push((name, existed));
        }
        Ok::<_, String>(())
    })();
    if let Err(error) = result { transaction.rollback().map_err(|rollback| format!("{error}; {rollback}"))?; return Err(error); }
    Ok(transaction)
}
fn wait_parent(pid: u32) -> Result<(), String> {
    #[cfg(windows)] {
        use windows_sys::Win32::{Foundation::{CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0}, System::Threading::{OpenProcess, WaitForSingleObject}};
        let handle = unsafe { OpenProcess(0x00100000 /* SYNCHRONIZE */, 0, pid) };
        if handle.is_null() { return if unsafe { GetLastError() } == ERROR_INVALID_PARAMETER { Ok(()) } else { Err("Nie można potwierdzić zamknięcia aplikacji".into()) }; }
        let result = unsafe { WaitForSingleObject(handle, 30_000) }; unsafe { CloseHandle(handle); }
        if result != WAIT_OBJECT_0 { return Err("Aplikacja nie zakończyła się; plików nie zmieniono".into()); }
    }
    #[cfg(not(windows))] let _ = pid;
    Ok(())
}
fn start_app(plan: &Plan, verify: bool) -> Result<Child, String> {
    let mut command = Command::new(plan.root.join("Quaestor.exe")); command.current_dir(&plan.root);
    if verify { command.env("QUAESTOR_UPDATE_ACK", &plan.token); } else { command.env_remove("QUAESTOR_UPDATE_ACK"); }
    hidden(&mut command); command.spawn().map_err(io)
}
fn ready_path(home: &Path, token: &str) -> PathBuf { home.join(format!("ready-{token}.json")) }
pub(super) fn committed(home: &Path, token: &str, pid: u32) -> bool {
    if uuid::Uuid::parse_str(token).is_err() { return false; }
    let Ok(bytes) = std::fs::read(home.join(format!("committed-{token}.json"))) else {return false;};
    serde_json::from_slice::<serde_json::Value>(&bytes).is_ok_and(|v|v["pid"] == pid && v["release"] == release_id())
}
pub(super) fn acknowledge(db: &Path) -> Result<(), String> {
    let Ok(token) = std::env::var("QUAESTOR_UPDATE_ACK") else { return Ok(()); };
    if uuid::Uuid::parse_str(&token).is_err() { return Err("Nieprawidłowy znacznik potwierdzenia aktualizacji".into()); }
    let home = db.parent().ok_or("Brak profilu")?.join("Updates"); std::fs::create_dir_all(&home).map_err(io)?;
    let value = serde_json::json!({"release":release_id(),"pid":std::process::id()});
    std::fs::write(ready_path(&home, &token), value.to_string()).map_err(io)
}
fn validate_plan(plan_path: &Path, plan: &Plan) -> Result<Catalog, String> {
    if uuid::Uuid::parse_str(&plan.token).is_err() || plan.parent_pid == 0 { return Err("Nieprawidłowy plan instalacji".into()); }
    let stage = plan.stage.canonicalize().map_err(io)?; let home = plan.home.canonicalize().map_err(io)?;
    if plan_path.canonicalize().map_err(io)?.parent() != Some(stage.as_path()) || stage.parent() != Some(home.as_path())
        || plan.db.parent().ok_or("Brak profilu")?.join("Updates").canonicalize().map_err(io)? != home
        || crate::data_path()?.canonicalize().map_err(io)? != plan.db.canonicalize().map_err(io)?
        || plan.database_backup.canonicalize().map_err(io)?.parent() != Some(crate::backup::backups_dir(&plan.db).canonicalize().map_err(io)?.as_path()) {
        return Err("Plan wskazuje poza katalog aktualizacji lub kopii tego profilu".into());
    }
    let raw = std::fs::read(stage.join("update.json")).map_err(io)?;
    let signature = std::fs::read_to_string(stage.join("update.sig")).map_err(io)?;
    verify(&raw, &signature, PUBLIC_KEY)
}
fn restore_database(plan: &Plan) -> Result<(), String> {
    // Wyłącznie po zatrzymaniu nowego procesu. Jego bazę zachowaj do diagnostyki.
    let failed = plan.home.join(format!("database-after-failed-update-{}.sqlite3", plan.token));
    if plan.db.exists() { std::fs::copy(&plan.db, &failed).map_err(io)?; }
    for suffix in ["-wal", "-shm"] {
        let path = PathBuf::from(format!("{}{suffix}", plan.db.display()));
        if path.exists() { std::fs::rename(&path, plan.home.join(format!("database-after-failed-update-{}{suffix}", plan.token))).map_err(io)?; }
    }
    std::fs::copy(&plan.database_backup, &plan.db).map_err(io)?; Ok(())
}
fn run(plan_path: &Path) -> Result<(), String> {
    let raw = std::fs::read(plan_path).map_err(io)?; if raw.len() > MAX_MANIFEST { return Err("Zbyt duży plan instalacji".into()); }
    let plan: Plan = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let catalog = validate_plan(plan_path, &plan)?;
    wait_parent(plan.parent_pid)?;
    let result = (|| {
        let mut transaction = apply_files(&plan.root, &plan.stage.join("payload"), &catalog)?;
        let started = (|| {
            let mut child = start_app(&plan, true)?;
            let deadline = Instant::now() + Duration::from_secs(30);
            let ack = ready_path(&plan.home, &plan.token);
            loop {
                if let Ok(bytes) = std::fs::read(&ack) {
                    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                        if value["pid"] == child.id() && value["release"] == catalog.release {
                            let committed = serde_json::json!({"pid":child.id(),"release":catalog.release});
                            if let Err(error) = std::fs::write(plan.home.join(format!("committed-{}.json", plan.token)), committed.to_string()) {
                                let _ = child.kill(); let _ = child.wait(); return Err(error.to_string());
                            }
                            return Ok(());
                        }
                        let _ = child.kill(); let _ = child.wait(); return Err("Nowy program potwierdził inny identyfikator wydania".into());
                    }
                }
                if child.try_wait().map_err(io)?.is_some() { return Err("Nowa aplikacja zakończyła się przed potwierdzeniem startu".into()); }
                if Instant::now() >= deadline { let _ = child.kill(); let _ = child.wait(); return Err("Nowa aplikacja nie potwierdziła startu".into()); }
                std::thread::sleep(Duration::from_millis(200));
            }
        })();
        if let Err(error) = started { transaction.rollback()?; restore_database(&plan)?; return Err(error); }
        Ok::<_, String>(())
    })();
    let status = serde_json::json!({"ok":result.is_ok(),"release":catalog.release,"message":result.as_ref().err(),"timestamp":crate::store::now()});
    let _ = std::fs::write(plan.home.join("last-result.json"), status.to_string());
    if result.is_ok() { let _ = std::fs::remove_file(plan.home.join("pending-update.json")); }
    if result.is_err() { let _ = start_app(&plan, false); }
    result
}
pub(super) fn cli() -> Option<i32> {
    match std::env::args().nth(1).as_deref() {
        Some("--update-info") => { println!("{}", serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"build":build_id(),"release":release_id(),"schema":crate::migrations::CURRENT,"platform":"windows-x86_64"})); Some(0) }
        Some("--apply-update") => {
            let result = std::env::args_os().nth(2).ok_or_else(|| "Brak planu aktualizacji".to_string()).and_then(|p| run(Path::new(&p)));
            match result { Ok(()) => {println!("{{\"ok\":true}}");Some(0)}, Err(error) => {println!("{}",serde_json::json!({"error":error}));Some(1)} }
        }
        _ => None,
    }
}

#[cfg(test)] pub(super) mod regression {
    use super::*;
    pub fn apply(root: &Path, payload: &Path, catalog: &Catalog) -> Result<(), String> { apply_files(root, payload, catalog).map(|_| ()) }
    pub fn rollback(root: &Path, payload: &Path, catalog: &Catalog) -> Result<(), String> { apply_files(root, payload, catalog)?.rollback() }
}
