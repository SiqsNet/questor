//! Import i eksport profili SSH (JSON, bez haseł) oraz kluczy OpenSSH z `%USERPROFILE%\.ssh`.
use crate::ssh_profiles::{self, SshProfile};
use crate::store::{now, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, path::{Path, PathBuf}, sync::Arc};
use tauri::State;

type S<'a> = State<'a, Arc<AppState>>;
const FORMAT: &str = "claude-proxy-ssh-profiles";
const MAX_PROFILES_FILE: u64 = 2 * 1024 * 1024;
const MAX_KEY_FILE: u64 = 64 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExportedProfile {
    pub name: String,
    pub group: String,
    pub target: String,
    #[serde(default)] pub username: String,
    #[serde(default)] pub port: Option<u16>,
    #[serde(default)] pub host_key: String,
    #[serde(default)] pub password: bool,
    /// Ścieżka do klucza prywatnego (pk-63). Przy imporcie pomijana, jeśli plik nie istnieje na tym komputerze.
    #[serde(default, skip_serializing_if = "String::is_empty")] pub identity_file: String,
}

#[derive(Serialize, Deserialize)]
struct ProfilesFile { format: String, version: u32, #[serde(default)] exported_at: String, profiles: Vec<ExportedProfile> }

pub fn profiles_json(profiles: Vec<SshProfile>) -> Result<String, String> {
    let profiles = profiles.into_iter().map(|p| ExportedProfile {
        name: p.name, group: p.group, target: p.target, username: p.username, port: p.port, host_key: p.host_key, password: p.password, identity_file: p.identity_file,
    }).collect();
    serde_json::to_string_pretty(&ProfilesFile { format: FORMAT.into(), version: 1, exported_at: now(), profiles }).map_err(|e| e.to_string())
}

pub fn parse_profiles(text: &str) -> Result<Vec<ExportedProfile>, String> {
    let file: ProfilesFile = serde_json::from_str(text).map_err(|_| "Plik nie jest eksportem profili SSH z AI Proxy.".to_string())?;
    if file.format != FORMAT || file.version != 1 { return Err("Nieobsługiwany format lub wersja pliku profili SSH.".into()); }
    if file.profiles.len() > 1000 { return Err("Plik zawiera więcej niż 1000 profili.".into()); }
    Ok(file.profiles)
}

fn profile_key(group: &str, name: &str) -> (String, String) { (group.trim().to_lowercase(), name.trim().to_lowercase()) }

/// Dodaje profile, których (grupa, nazwa) jeszcze nie ma. Hasła nie są importowane.
pub fn import_profiles(state: &AppState, profiles: Vec<ExportedProfile>) -> Result<Value, String> {
    let mut existing: HashSet<_> = ssh_profiles::list(state)?.iter().map(|p| profile_key(&p.group, &p.name)).collect();
    let (mut imported, mut skipped, mut errors) = (0, 0, Vec::new());
    for p in profiles {
        let key = profile_key(&p.group, &p.name);
        if existing.contains(&key) { skipped += 1; continue; }
        let label = format!("{} / {}", p.group.trim(), p.name.trim());
        let profile = SshProfile { id: None, name: p.name, group: p.group, target: p.target, password: p.password,
            password_present: false, username: p.username, port: p.port, host_key: p.host_key,
            identity_file: if Path::new(&p.identity_file).is_file() { p.identity_file } else { String::new() } };
        match ssh_profiles::save(state, profile, "", false) {
            Ok(_) => { imported += 1; existing.insert(key); }
            Err(error) => if errors.len() < 20 { errors.push(format!("{label}: {error}")); },
        }
    }
    Ok(json!({"imported": imported, "skipped": skipped, "errors": errors}))
}

// ---------- klucze OpenSSH ----------

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct KeyFile { pub name: String, pub kind: &'static str, pub size: u64 }

pub fn ssh_dir() -> Result<PathBuf, String> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|home| PathBuf::from(home).join(".ssh"))
        .ok_or_else(|| "Nie można ustalić katalogu profilu użytkownika.".into())
}

/// `private` (blok PEM/OpenSSH z PRIVATE KEY) albo `public` (jedna linia `ssh-…`/`ecdsa-…`).
pub fn classify(bytes: &[u8]) -> Option<&'static str> {
    let text = std::str::from_utf8(bytes).ok()?.trim();
    let first = text.lines().next()?;
    if first.starts_with("-----BEGIN ") && first.ends_with("PRIVATE KEY-----") && text.contains("-----END ") { return Some("private"); }
    let public = ["ssh-ed25519 ", "ssh-rsa ", "ssh-dss ", "ecdsa-sha2-", "sk-ssh-ed25519@openssh.com ", "sk-ecdsa-sha2-"].iter().any(|p| first.starts_with(p));
    (public && text.lines().count() == 1).then_some("public")
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 255 && name != "." && name != ".." && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
}

fn read_key(path: &Path) -> Result<(Vec<u8>, &'static str), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| "nie można odczytać pliku".to_string())?;
    if !meta.is_file() { return Err("to nie jest zwykły plik".into()); }
    if meta.len() > MAX_KEY_FILE { return Err("plik jest większy niż 64 KB".into()); }
    let bytes = std::fs::read(path).map_err(|_| "nie można odczytać pliku".to_string())?;
    let kind = classify(&bytes).ok_or_else(|| "to nie jest klucz OpenSSH (prywatny PEM/OpenSSH albo publiczny .pub)".to_string())?;
    Ok((bytes, kind))
}

pub fn list_keys(dir: &Path) -> Vec<KeyFile> {
    let mut keys: Vec<KeyFile> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let (_, kind) = read_key(&path).ok()?;
        Some(KeyFile { name, kind, size: std::fs::metadata(&path).ok()?.len() })
    }).collect();
    keys.sort_by(|a, b| a.name.cmp(&b.name));
    keys
}

/// Klucz prywatny: tylko bieżący użytkownik (OpenSSH na Windows odrzuca klucze z szerszym ACL).
fn restrict(path: &Path) -> Result<(), String> {
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        // Nowy ACL usuwa również jawne wpisy (np. SID sesji logowania), których
        // samo icacls /inheritance:r /grant:r nie usuwa. Ścieżka nie jest kodem.
        let powershell = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Brak SystemRoot")?)
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let script = r#"$ErrorActionPreference='Stop';
$me=[System.Security.Principal.WindowsIdentity]::GetCurrent().User;
$p=$env:QUAESTOR_SSH_ACL_PATH;
if ([System.IO.Directory]::Exists($p)) {$acl=[System.Security.AccessControl.DirectorySecurity]::new()}
else {$acl=[System.Security.AccessControl.FileSecurity]::new()};
$acl.SetOwner($me); $acl.SetAccessRuleProtection($true,$false);
$acl.AddAccessRule([System.Security.AccessControl.FileSystemAccessRule]::new($me,'FullControl','Allow'));
if ([System.IO.Directory]::Exists($p)) {[System.IO.Directory]::SetAccessControl($p,$acl)}
else {[System.IO.File]::SetAccessControl($p,$acl)}"#;
        let result = std::process::Command::new(powershell).args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("QUAESTOR_SSH_ACL_PATH", path)
            .creation_flags(0x08000000).output()
            .map_err(|error| format!("Ustawienie ACL: {error}"))?;
        if !result.status.success() { return Err(format!("Nie można ustawić uprawnień tylko dla bieżącego użytkownika: {}", String::from_utf8_lossy(&result.stderr))); }
    }
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Kopia tylko na czas sesji: źródłowy klucz i jego ACL pozostają bez zmian.
/// ACL jest ograniczany przed zapisaniem jakichkolwiek bajtów klucza.
#[cfg(windows)]
pub fn session_identity(source: &Path, directory: &mut Option<tempfile::TempDir>) -> Result<PathBuf, String> {
    use std::io::Write;
    if directory.is_none() {
        *directory = Some(tempfile::Builder::new().prefix("quaestor-ssh-").tempdir()
            .map_err(|_| "Nie można przygotować katalogu klucza sesji SSH.".to_string())?);
    }
    let dir = directory.as_ref().unwrap().path();
    restrict(dir)?;
    let path = dir.join("identity");
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)
        .map_err(|_| "Nie można przygotować kopii klucza SSH.".to_string())?;
    restrict(&path).map_err(|_| "Nie można zabezpieczyć kopii klucza SSH.".to_string())?;
    let (bytes, kind) = read_key(source).map_err(|error| format!("Klucz SSH: {error}"))?;
    if kind != "private" { return Err("Wybierz klucz prywatny SSH.".into()); }
    file.write_all(&bytes).map_err(|_| "Nie można zapisać kopii klucza SSH.".to_string())?;
    Ok(path)
}

/// Kopiuje pliki kluczy do `target_dir` bez nadpisywania istniejących.
pub fn copy_keys(sources: &[PathBuf], target_dir: &Path) -> Value {
    let (mut copied, mut skipped, mut warnings) = (Vec::new(), Vec::new(), Vec::new());
    if let Err(error) = std::fs::create_dir_all(target_dir) {
        return json!({"copied": copied, "skipped": [{"name": target_dir.display().to_string(), "reason": format!("nie można utworzyć folderu: {error}")}], "warnings": warnings});
    }
    for source in sources {
        let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let result = (|| {
            if !valid_name(&name) { return Err("niedozwolona nazwa pliku".to_string()); }
            let (bytes, kind) = read_key(source)?;
            let target = target_dir.join(&name);
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists { "plik o tej nazwie już istnieje w miejscu docelowym".to_string() } else { error.to_string() }
            })?;
            std::io::Write::write_all(&mut file, &bytes).map_err(|error| error.to_string())?;
            drop(file);
            Ok((target, kind))
        })();
        match result {
            Ok((target, kind)) => {
                if kind == "private" { if let Err(error) = restrict(&target) { warnings.push(format!("{name}: {error}")); } }
                copied.push(name);
            }
            Err(reason) => skipped.push(json!({"name": name, "reason": reason})),
        }
    }
    json!({"copied": copied, "skipped": skipped, "warnings": warnings})
}

fn count(result: &Value, key: &str) -> usize { result[key].as_array().map_or(0, Vec::len) }

// ---------- komendy Tauri ----------

#[tauri::command]
pub async fn ssh_profiles_export(window: tauri::WebviewWindow, state: S<'_>) -> Result<Option<String>, String> {
    let profiles = ssh_profiles::list(&state)?;
    if profiles.is_empty() { return Err("Brak profili SSH do eksportu.".into()); }
    let count = profiles.len();
    let text = profiles_json(profiles)?;
    let target = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Eksportuj profile SSH")
        .add_filter("JSON", &["json"]).set_file_name("profile-ssh.json").save_file().await;
    let Some(target) = target else { return Ok(None); };
    std::fs::write(target.path(), text).map_err(|error| format!("Nie udało się zapisać pliku. {error}"))?;
    state.log("info", "ssh", "profiles_export", "success", None, json!({"count": count}), "Wyeksportowano profile SSH")?;
    Ok(Some(target.path().to_string_lossy().into()))
}

#[tauri::command]
pub async fn ssh_profiles_import(window: tauri::WebviewWindow, state: S<'_>) -> Result<Option<Value>, String> {
    let source = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Importuj profile SSH").add_filter("JSON", &["json"]).pick_file().await;
    let Some(source) = source else { return Ok(None); };
    let meta = std::fs::metadata(source.path()).map_err(|_| "Nie można odczytać pliku.".to_string())?;
    if meta.len() > MAX_PROFILES_FILE { return Err("Plik profili jest większy niż 2 MB.".into()); }
    let text = std::fs::read_to_string(source.path()).map_err(|_| "Plik nie jest tekstem UTF-8.".to_string())?;
    let result = import_profiles(&state, parse_profiles(&text)?)?;
    state.log("info", "ssh", "profiles_import", "success", None, json!({"imported": result["imported"], "skipped": result["skipped"]}), "Zaimportowano profile SSH")?;
    Ok(Some(result))
}

#[tauri::command]
pub fn ssh_keys_list() -> Result<Value, String> {
    let dir = ssh_dir()?;
    Ok(json!({"dir": dir, "keys": list_keys(&dir)}))
}

#[tauri::command]
pub async fn ssh_keys_import(window: tauri::WebviewWindow, state: S<'_>) -> Result<Option<Value>, String> {
    let picked = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Wybierz pliki kluczy SSH do skopiowania do .ssh").pick_files().await;
    let Some(picked) = picked else { return Ok(None); };
    let dir = ssh_dir()?;
    let sources: Vec<PathBuf> = picked.iter().map(|file| file.path().to_path_buf()).collect();
    let result = copy_keys(&sources, &dir);
    state.log("info", "ssh", "keys_import", "success", None, json!({"copied": count(&result, "copied"), "skipped": count(&result, "skipped")}), "Zaimportowano klucze SSH")?;
    Ok(Some(json!({"result": result, "dir": dir, "keys": list_keys(&dir)})))
}

#[tauri::command]
pub async fn ssh_keys_export(window: tauri::WebviewWindow, state: S<'_>, names: Vec<String>) -> Result<Option<Value>, String> {
    if names.is_empty() { return Err("Zaznacz klucze do eksportu.".into()); }
    if names.iter().any(|name| !valid_name(name)) { return Err("Niedozwolona nazwa pliku klucza.".into()); }
    let target = rfd::AsyncFileDialog::new().set_parent(&window).set_title("Wybierz folder na wyeksportowane klucze SSH").pick_folder().await;
    let Some(target) = target else { return Ok(None); };
    let dir = ssh_dir()?;
    if target.path() == dir.as_path() { return Err("Wybierz folder inny niż .ssh.".into()); }
    let sources: Vec<PathBuf> = names.iter().map(|name| dir.join(name)).collect();
    let result = copy_keys(&sources, target.path());
    state.log("info", "ssh", "keys_export", "success", None, json!({"copied": count(&result, "copied"), "skipped": count(&result, "skipped")}), "Wyeksportowano klucze SSH")?;
    Ok(Some(result))
}

#[cfg(test)] mod tests {
    #[cfg(windows)]
    #[test]
    fn session_key_is_accepted_by_openssh_without_changing_source_and_removed_on_drop() {
        use std::process::Command;
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("key with spaces");
        let keygen = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/OpenSSH/ssh-keygen.exe");
        assert!(Command::new(&keygen).args(["-q", "-t", "ed25519", "-N", ""]).arg("-f").arg(&source).status().unwrap().success());
        assert!(Command::new("icacls").arg(&source).args(["/grant", "*S-1-1-0:R"]).output().unwrap().status.success());
        let original = std::fs::read(&source).unwrap();
        let source_acl = Command::new("icacls").arg(&source).output().unwrap().stdout;
        assert!(!Command::new(&keygen).args(["-y", "-f"]).arg(&source).output().unwrap().status.success());
        let mut directory = None;
        let key = super::session_identity(&source, &mut directory).unwrap();
        assert_eq!(std::fs::read(&key).unwrap(), original);
        let check = Command::new(&keygen).args(["-y", "-f"]).arg(&key).output().unwrap();
        assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stderr));
        assert_eq!(Command::new("icacls").arg(&source).output().unwrap().stdout, source_acl);
        drop(directory);
        assert!(!key.exists());
        assert_eq!(std::fs::read(&source).unwrap(), original);
    }
    use super::*;

    const PRIVATE: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n-----END OPENSSH PRIVATE KEY-----\n";
    const PUBLIC: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFixture fixture@host\n";

    #[test] fn key_files_are_classified() {
        assert_eq!(classify(PRIVATE.as_bytes()), Some("private"));
        assert_eq!(classify(b"-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----"), Some("private"));
        assert_eq!(classify(PUBLIC.as_bytes()), Some("public"));
        assert_eq!(classify(b"Host x\n  HostName y"), None);
        assert_eq!(classify(b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----"), None);
        assert_eq!(classify(b"host ssh-ed25519 AAAA"), None);
        assert_eq!(classify(&[0xff, 0xfe]), None);
        for name in ["", ".", "..", "a/b", "a\\b", "C:x", "a\nb"] { assert!(!valid_name(name), "{name:?}"); }
        assert!(valid_name("id_ed25519.pub"));
    }

    #[test] fn copying_keys_skips_other_files_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let (source, target) = (dir.path().join("zrodlo"), dir.path().join(".ssh"));
        std::fs::create_dir_all(&source).unwrap();
        for (name, text) in [("id_ed25519", PRIVATE), ("id_ed25519.pub", PUBLIC), ("config", "Host x"), ("known_hosts", "x ssh-ed25519 AAAA")] {
            std::fs::write(source.join(name), text).unwrap();
        }
        let sources: Vec<PathBuf> = ["id_ed25519", "id_ed25519.pub", "config"].iter().map(|n| source.join(n)).collect();
        let first = copy_keys(&sources, &target);
        assert_eq!(first["copied"], json!(["id_ed25519", "id_ed25519.pub"]));
        assert_eq!(first["skipped"][0]["name"], "config");
        assert_eq!(list_keys(&target), vec![KeyFile { name: "id_ed25519".into(), kind: "private", size: PRIVATE.len() as u64 }, KeyFile { name: "id_ed25519.pub".into(), kind: "public", size: PUBLIC.len() as u64 }]);
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(target.join("id_ed25519")).unwrap().permissions().mode() & 0o777, 0o600); }
        std::fs::write(source.join("id_ed25519"), PRIVATE.replace("AAAAA", "BBBBB")).unwrap();
        let second = copy_keys(&sources[..1], &target);
        assert!(second["skipped"][0]["reason"].as_str().unwrap().contains("już istnieje"));
        assert_eq!(std::fs::read_to_string(target.join("id_ed25519")).unwrap(), PRIVATE);
        assert_eq!(list_keys(&source).len(), 2);
    }

    #[test] fn profiles_round_trip_without_secrets() {
        let profile = SshProfile { id: Some("x".into()), name: "Web".into(), group: "Prod".into(), target: "web01".into(), password: true,
            password_present: true, username: "admin".into(), port: Some(2222), host_key: String::new(), identity_file: String::new() };
        let text = profiles_json(vec![profile]).unwrap();
        assert!(!text.contains("password_present") && !text.contains("\"id\""));
        let parsed = parse_profiles(&text).unwrap();
        assert_eq!(parsed[0], ExportedProfile { name: "Web".into(), group: "Prod".into(), target: "web01".into(), username: "admin".into(), port: Some(2222), host_key: String::new(), password: true, identity_file: String::new() });
        assert!(parse_profiles("{\"format\":\"inne\",\"version\":1,\"profiles\":[]}").is_err());
        assert!(parse_profiles("[]").is_err());
    }
}
