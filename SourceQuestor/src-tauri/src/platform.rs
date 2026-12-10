//! Ścieżki i drobne różnice między Windows a Linuksem.

use std::path::PathBuf;

const APP_DIR: &str = "Quaestor";
pub const DB_FILE: &str = "Quaestor.sqlite3";

/// `%LOCALAPPDATA%` (Windows) albo `$XDG_DATA_HOME`, domyślnie `~/.local/share` (Linux).
fn base_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        Ok(PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Brak katalogu LOCALAPPDATA")?))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
            .ok_or_else(|| "Brak katalogu domowego (HOME)".to_string())
    }
}

/// Katalog danych aplikacji: `%LOCALAPPDATA%\Quaestor` (Windows)
/// albo `$XDG_DATA_HOME/Quaestor`, domyślnie `~/.local/share/Quaestor` (Linux).
pub fn data_dir() -> Result<PathBuf, String> {
    Ok(base_dir()?.join(APP_DIR))
}

/// Katalog na gniazdo mostu MCP. Preferuje `$XDG_RUNTIME_DIR` (tmpfs, 0700, tylko ten użytkownik).
#[cfg(unix)]
pub fn runtime_dir() -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_dir()) {
        return Ok(dir);
    }
    // Zapas: katalog prywatny w /tmp, zawsze sprawdzamy właściciela i prawa.
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    let dir = std::env::temp_dir().join(format!("quaestor-{user}"));
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    let meta = std::fs::symlink_metadata(&dir).map_err(|e| format!("Brak katalogu gniazda MCP: {e}"))?;
    let home_uid = std::env::var_os("HOME").and_then(|h| std::fs::metadata(h).ok()).map(|m| m.uid());
    if !meta.is_dir() || meta.file_type().is_symlink() || Some(meta.uid()) != home_uid {
        return Err("Katalog gniazda MCP należy do innego użytkownika.".into());
    }
    if meta.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(dir)
}
