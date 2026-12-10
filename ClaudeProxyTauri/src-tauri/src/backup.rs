//! Kopie, eksport i import bazy SQLite (Ustawienia → Logi i dane).
//!
//! - Kopia i eksport: `VACUUM INTO`, czyli spójny zrzut otwartej bazy bez zatrzymywania aplikacji.
//! - Przywrócenie kopii i import: plik jest sprawdzany i odkładany jako `<baza>.przywroc`.
//!   Podmiana następuje przy następnym starcie (`apply_pending`), zanim aplikacja otworzy bazę.
//!   Dotychczasowa baza trafia do `Kopie/` z dopiskiem `przed-przywroceniem`.
//! - Sekrety (DPAPI) są w kopii, ale działają tylko na tym samym koncie Windows.
use crate::store::AppState;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::{json, Value};
use std::{io::Read, path::{Path, PathBuf}, sync::Arc};
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;
const DIR: &str = "Kopie";
const EXT: &str = "sqlite3";
const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

#[derive(Serialize, Debug, Clone)]
pub struct Backup { pub name: String, pub size: u64, pub created_at: String }

pub fn backups_dir(db: &Path) -> PathBuf { db.parent().map(Path::to_path_buf).unwrap_or_default().join(DIR) }

fn with_suffix(path: &Path, suffix: &str) -> PathBuf { let mut value = path.as_os_str().to_owned(); value.push(suffix); PathBuf::from(value) }
pub fn pending_path(db: &Path) -> PathBuf { with_suffix(db, ".przywroc") }

fn stamp() -> String { chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string() }

/// Nowa, nieistniejąca ścieżka `Quaestor_<data>[_<etykieta>][_n].sqlite3`.
fn unique(dir: &Path, label: &str) -> PathBuf {
    let base = if label.is_empty() { format!("Quaestor_{}", stamp()) } else { format!("Quaestor_{}_{label}", stamp()) };
    let mut path = dir.join(format!("{base}.{EXT}"));
    let mut n = 2;
    while path.exists() { path = dir.join(format!("{base}_{n}.{EXT}")); n += 1; }
    path
}

fn describe(path: &Path) -> Option<Backup> {
    let meta = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file())?;
    let modified = meta.modified().ok().map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)).unwrap_or_default();
    Some(Backup { name: path.file_name()?.to_string_lossy().into_owned(), size: meta.len(), created_at: modified })
}

/// Spójna kopia otwartej bazy do nieistniejącego pliku.
pub fn snapshot(db: &Connection, target: &Path) -> Result<(), String> {
    if target.exists() { return Err("Plik docelowy kopii już istnieje.".into()); }
    db.execute("VACUUM INTO ?1", [target.to_string_lossy()]).map(|_| ()).map_err(|error| format!("Nie udało się utworzyć kopii bazy: {error}"))
}

/// Sprawdza, czy plik jest nieuszkodzoną bazą Quaestor.
pub fn validate(path: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| "Nie można odczytać wybranego pliku.".to_string())?;
    if !meta.is_file() { return Err("Wskaż zwykły plik bazy (.sqlite3).".into()); }
    let mut header = [0u8; 16];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut header)).map_err(|_| "Plik jest za krótki albo nie jest bazą SQLite.".to_string())?;
    if &header != SQLITE_HEADER { return Err("Plik nie jest bazą SQLite.".into()); }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|error| format!("Nie można otworzyć bazy: {error}"))?;
    let check: String = db.query_row("PRAGMA quick_check", [], |row| row.get(0)).map_err(|error| format!("Nie można sprawdzić bazy: {error}"))?;
    if check != "ok" { return Err("Plik bazy jest uszkodzony (quick_check).".into()); }
    let tables: i64 = db.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('settings','secrets','conversations','messages')", [], |row| row.get(0)).map_err(|error| error.to_string())?;
    if tables < 4 { return Err("To nie jest baza Quaestor (brak tabel settings, secrets, conversations, messages).".into()); }
    Ok(())
}

pub fn list(db: &Path) -> Vec<Backup> {
    let mut rows: Vec<Backup> = std::fs::read_dir(backups_dir(db)).into_iter().flatten().flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == EXT))
        .filter_map(|path| describe(&path)).collect();
    rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.name.cmp(&a.name)));
    rows
}

/// Ścieżka kopii z `Kopie/` po samej nazwie pliku (bez separatorów i `..`).
pub fn archive_path(db: &Path, name: &str) -> Result<PathBuf, String> {
    let valid = !name.is_empty() && name.len() <= 200 && !name.starts_with('.') && name.ends_with(&format!(".{EXT}"))
        && !name.contains(['/', '\\', ':']) && !name.chars().any(char::is_control);
    let path = backups_dir(db).join(name);
    if !valid || describe(&path).is_none() { return Err("Nie znaleziono tej kopii.".into()); }
    Ok(path)
}

pub fn create(db: &Connection, db_path: &Path, label: &str) -> Result<Backup, String> {
    let dir = backups_dir(db_path);
    std::fs::create_dir_all(&dir).map_err(|error| format!("Nie można utworzyć folderu kopii: {error}"))?;
    let target = unique(&dir, label);
    snapshot(db, &target)?;
    describe(&target).ok_or_else(|| "Kopia nie powstała.".into())
}

/// Odkłada plik do przywrócenia przy następnym starcie.
pub fn stage(db_path: &Path, source: &Path) -> Result<(), String> {
    validate(source)?;
    let pending = pending_path(db_path);
    let tmp = with_suffix(&pending, ".tmp");
    let _ = std::fs::remove_file(&tmp);
    std::fs::copy(source, &tmp).map_err(|error| format!("Nie można skopiować pliku bazy: {error}"))?;
    if let Err(error) = validate(&tmp) { let _ = std::fs::remove_file(&tmp); return Err(error); }
    let _ = std::fs::remove_file(&pending);
    std::fs::rename(&tmp, &pending).map_err(|error| format!("Nie można przygotować przywracania: {error}"))
}

pub fn cancel(db_path: &Path) -> Result<(), String> {
    match std::fs::remove_file(pending_path(db_path)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Nie można anulować przywracania: {error}")),
    }
}

/// Wywoływane przy starcie, przed otwarciem bazy. Zwraca opis wykonanej podmiany.
pub fn apply_pending(db_path: &Path) -> Result<Option<String>, String> {
    let pending = pending_path(db_path);
    if !pending.exists() { return Ok(None); }
    if let Err(error) = validate(&pending) {
        let rejected = with_suffix(&pending, ".odrzucona");
        let _ = std::fs::remove_file(&rejected);
        let _ = std::fs::rename(&pending, &rejected);
        return Err(format!("Pominięto przywracanie bazy: {error}"));
    }
    let mut previous: Option<PathBuf> = None;
    if db_path.exists() {
        let dir = backups_dir(db_path);
        std::fs::create_dir_all(&dir).map_err(|error| format!("Nie można utworzyć folderu kopii: {error}"))?;
        let old = unique(&dir, "przed-przywroceniem");
        std::fs::rename(db_path, &old).map_err(|error| format!("Nie można odłożyć bieżącej bazy (czy inny proces jej używa?): {error}"))?;
        for suffix in ["-journal", "-wal", "-shm"] {
            let side = with_suffix(db_path, suffix);
            if side.exists() { let _ = std::fs::rename(&side, with_suffix(&old, suffix)); }
        }
        previous = Some(old);
    }
    if let Err(error) = std::fs::rename(&pending, db_path) {
        // Bez tego aplikacja wystartowałaby z nową, pustą bazą.
        if let Some(old) = &previous {
            let _ = std::fs::rename(old, db_path);
            for suffix in ["-journal", "-wal", "-shm"] {
                let side = with_suffix(old, suffix);
                if side.exists() { let _ = std::fs::rename(&side, with_suffix(db_path, suffix)); }
            }
        }
        return Err(format!("Nie można podstawić przywracanej bazy, zostaje dotychczasowa: {error}"));
    }
    // Baza z importu może pochodzić z innej instalacji: automatyczne zatwierdzanie PowerShell zawsze wyłączone po przywróceniu.
    let reset = Connection::open(db_path).and_then(|db| db.execute("UPDATE settings SET value='0' WHERE key='auto_approve_powershell' OR substr(key,1,26)='conversation_auto_approve:'", []));
    let note = if reset.is_err() { " Nie udało się wyłączyć automatycznego zatwierdzania PowerShell — sprawdź ustawienie." } else { " Automatyczne zatwierdzanie PowerShell wyłączone." };
    Ok(Some(match previous.as_ref().and_then(|old| old.file_name()) {
        Some(name) => format!("Przywrócono bazę. Poprzednia baza: {DIR}/{}.{note}", name.to_string_lossy()),
        None => format!("Przywrócono bazę.{note}"),
    }))
}

fn db_path(state: &AppState) -> PathBuf { PathBuf::from(&state.db_path) }

fn overview(state: &AppState) -> Value {
    let path = db_path(state);
    json!({"backups": list(&path), "dir": backups_dir(&path), "pending_restore": pending_path(&path).exists()})
}

fn idle(state: &AppState) -> Result<(), String> {
    if state.active.lock().map_err(|_| "Blokada zadania")?.is_some() { return Err("Zakończ aktywne zadanie przed operacją na bazie.".into()); }
    Ok(())
}

#[tauri::command]
pub fn backup_list(state: S) -> Result<Value, String> { Ok(overview(&state)) }

#[tauri::command]
pub fn backup_create(state: S) -> Result<Value, String> {
    let path = db_path(&state);
    let backup = state.with_db(|db| Ok(create(db, &path, "")))??;
    state.log("info", "backup", "create", "success", None, json!({"size": backup.size}), "Utworzono kopię bazy")?;
    Ok(overview(&state))
}

#[tauri::command]
pub fn backup_delete(state: S, name: String) -> Result<Value, String> {
    let path = archive_path(&db_path(&state), &name)?;
    std::fs::remove_file(path).map_err(|error| format!("Nie można usunąć kopii: {error}"))?;
    state.log("info", "backup", "delete", "success", None, json!({}), "Usunięto kopię bazy")?;
    Ok(overview(&state))
}

#[tauri::command]
pub fn backup_restore(state: S, name: String) -> Result<Value, String> {
    idle(&state)?;
    let db = db_path(&state);
    stage(&db, &archive_path(&db, &name)?)?;
    state.log("info", "backup", "restore_staged", "success", None, json!({}), "Kopia czeka na przywrócenie przy ponownym uruchomieniu")?;
    Ok(overview(&state))
}

#[tauri::command]
pub fn backup_cancel_restore(state: S) -> Result<Value, String> {
    cancel(&db_path(&state))?;
    state.log("info", "backup", "restore_cancelled", "success", None, json!({}), "Anulowano przywracanie bazy")?;
    Ok(overview(&state))
}

#[tauri::command]
pub async fn backup_export(window: tauri::WebviewWindow, state: S<'_>) -> Result<Option<String>, String> {
    let target = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Eksportuj bazę konfiguracji")
        .add_filter("Baza SQLite", &[EXT]).set_file_name(format!("Quaestor_{}.{EXT}", stamp())).save_file().await;
    let Some(target) = target else { return Ok(None); };
    let path = db_path(&state);
    let dir = backups_dir(&path);
    std::fs::create_dir_all(&dir).map_err(|error| format!("Nie można utworzyć folderu kopii: {error}"))?;
    let tmp = unique(&dir, "eksport-tmp");
    state.with_db(|db| Ok(snapshot(db, &tmp)))??;
    let copied = std::fs::copy(&tmp, target.path());
    let _ = std::fs::remove_file(&tmp);
    if let Err(error) = copied {
        state.log("error", "backup", "export", "error", None, json!({"os_error": error.raw_os_error()}), "Eksport bazy nie powiódł się")?;
        return Err(format!("Nie udało się zapisać bazy w wybranym miejscu. {error}"));
    }
    state.log("info", "backup", "export", "success", None, json!({}), "Wyeksportowano bazę")?;
    Ok(Some(target.path().to_string_lossy().into()))
}

#[tauri::command]
pub async fn backup_import(window: tauri::WebviewWindow, state: S<'_>) -> Result<Option<Value>, String> {
    idle(&state)?;
    let source = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Importuj bazę konfiguracji")
        .add_filter("Baza SQLite", &[EXT, "db", "sqlite"]).pick_file().await;
    let Some(source) = source else { return Ok(None); };
    let db = db_path(&state);
    if source.path() == db.as_path() { return Err("Wskazano bieżącą bazę aplikacji.".into()); }
    stage(&db, source.path())?;
    state.log("info", "backup", "import_staged", "success", None, json!({}), "Zaimportowana baza czeka na ponowne uruchomienie")?;
    Ok(Some(overview(&state)))
}

/// Zamyka aplikację, żeby przy następnym starcie podstawić przywracaną bazę.
#[tauri::command]
pub fn backup_close_app(app: tauri::AppHandle) { app.exit(0); }

#[cfg(test)] mod tests {
    use super::*;

    fn fixture_db(path: &Path, marker: &str) {
        let db = Connection::open(path).unwrap();
        db.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT); CREATE TABLE secrets(key TEXT PRIMARY KEY,value BLOB);
            CREATE TABLE conversations(id TEXT PRIMARY KEY); CREATE TABLE messages(id TEXT PRIMARY KEY);").unwrap();
        db.execute("INSERT INTO settings VALUES('marker',?1)", [marker]).unwrap();
        db.execute("INSERT INTO settings VALUES('auto_approve_powershell','1')", []).unwrap();
        db.execute("INSERT INTO settings VALUES('conversation_auto_approve:fixture','1')", []).unwrap();
    }
    fn marker(path: &Path) -> String { Connection::open(path).unwrap().query_row("SELECT value FROM settings WHERE key='marker'", [], |r| r.get(0)).unwrap() }

    #[test] fn backup_restore_cycle_keeps_previous_database() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("Quaestor.sqlite3");
        fixture_db(&db_path, "A");
        let backup = { let db = Connection::open(&db_path).unwrap(); create(&db, &db_path, "").unwrap() };
        assert_eq!(list(&db_path).len(), 1);
        Connection::open(&db_path).unwrap().execute("UPDATE settings SET value='B'", []).unwrap();
        stage(&db_path, &archive_path(&db_path, &backup.name).unwrap()).unwrap();
        assert!(pending_path(&db_path).exists());
        assert!(apply_pending(&db_path).unwrap().unwrap().contains("przed-przywroceniem"));
        assert_eq!(marker(&db_path), "A");
        assert_eq!(Connection::open(&db_path).unwrap().query_row("SELECT value FROM settings WHERE key='auto_approve_powershell'", [], |r| r.get::<_, String>(0)).unwrap(), "0");
        assert_eq!(Connection::open(&db_path).unwrap().query_row("SELECT value FROM settings WHERE key='conversation_auto_approve:fixture'", [], |r| r.get::<_, String>(0)).unwrap(), "0");
        assert!(!pending_path(&db_path).exists());
        let kept = list(&db_path).into_iter().find(|b| b.name.contains("przed-przywroceniem")).unwrap();
        assert_eq!(marker(&backups_dir(&db_path).join(kept.name)), "B");
        assert_eq!(apply_pending(&db_path).unwrap(), None);
    }

    #[test] fn invalid_files_and_names_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("Quaestor.sqlite3");
        fixture_db(&db_path, "A");
        let text = dir.path().join("notatka.sqlite3");
        std::fs::write(&text, "to nie jest baza").unwrap();
        assert!(validate(&text).is_err());
        let foreign = dir.path().join("obca.sqlite3");
        Connection::open(&foreign).unwrap().execute_batch("CREATE TABLE x(a);").unwrap();
        assert!(validate(&foreign).unwrap_err().contains("Quaestor"));
        assert!(stage(&db_path, &foreign).is_err());
        assert!(!pending_path(&db_path).exists());
        for name in ["../Quaestor.sqlite3", "..\\x.sqlite3", "C:x.sqlite3", "brak.sqlite3", ""] { assert!(archive_path(&db_path, name).is_err(), "{name}"); }
        std::fs::write(pending_path(&db_path), "uszkodzona").unwrap();
        assert!(apply_pending(&db_path).is_err());
        assert_eq!(marker(&db_path), "A");
        assert!(!pending_path(&db_path).exists());
        cancel(&db_path).unwrap();
    }
}
