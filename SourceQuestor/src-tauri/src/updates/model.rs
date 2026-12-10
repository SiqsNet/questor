use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{digest, signature};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::Read, path::{Path, PathBuf}};

pub const BASE_URL: &str = "https://pomoclider.pl/questor/";
pub const PUBLIC_KEY: &str = include_str!("../../update-public-key.txt");
pub const MAX_MANIFEST: usize = 2 * 1024 * 1024;
pub const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_FILE: u64 = 512 * 1024 * 1024;

pub fn build_id() -> u64 { env!("QUAESTOR_BUILD_ID").parse().expect("build id") }
pub fn release_id() -> String { format!("{}+{}", env!("CARGO_PKG_VERSION"), build_id()) }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub format: u32, pub release: String, pub version: String, pub build: u64,
    pub platform: String, pub schema: i64, pub notes: String, pub files: Vec<File>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File { pub path: String, pub size: u64, pub sha256: String, pub url: String }

pub fn verify(raw: &[u8], signature: &str, key: &str) -> Result<Catalog, String> {
    if raw.len() > MAX_MANIFEST { return Err("Manifest aktualizacji jest zbyt duży".into()); }
    let key = STANDARD.decode(key.trim()).map_err(|_| "Nieprawidłowy publiczny klucz aktualizacji")?;
    let signature = STANDARD.decode(signature.trim()).map_err(|_| "Nieprawidłowy podpis aktualizacji")?;
    signature::UnparsedPublicKey::new(&signature::ED25519, key).verify(raw, &signature)
        .map_err(|_| "Podpis aktualizacji nie pasuje — pliki nie zostaną zainstalowane")?;
    let catalog: Catalog = serde_json::from_slice(raw).map_err(|e| format!("Nieprawidłowy manifest: {e}"))?;
    validate(&catalog)?; Ok(catalog)
}
pub fn valid_release(value: &str) -> bool {
    !value.is_empty() && value.len() <= 100 && value.bytes().all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c))
}
pub fn relative(value: &str) -> Result<PathBuf, String> {
    if value.is_empty() || value.len() > 220 || value.contains('\\') || value.starts_with('/') {
        return Err("Nieprawidłowa ścieżka pliku aktualizacji".into());
    }
    for part in value.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        if part.is_empty() || part == "." || part == ".." || part.ends_with('.')
            || !part.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-@+".contains(&c))
            || ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"].contains(&stem.as_str()) {
            return Err(format!("Niedozwolona ścieżka aktualizacji: {value}"));
        }
    }
    Ok(value.split('/').collect())
}
pub fn allowed(value: &str) -> bool {
    value == "Quaestor.exe" || value == "README.md" || value.starts_with("browser-runtime/") || value.starts_with("docs/")
}
pub fn validate(c: &Catalog) -> Result<(), String> {
    if c.format != 1 || c.platform != "windows-x86_64" || c.schema < 1 || c.build == 0
        || !valid_release(&c.release) || !valid_release(&c.version) || c.release != format!("{}+{}", c.version, c.build)
        || c.notes.len() > 16_000 || c.files.is_empty() || c.files.len() > 10_000 {
        return Err("Niezgodny format, platforma lub identyfikator aktualizacji".into());
    }
    let mut seen = HashSet::new(); let mut total = 0u64; let mut executable = false;
    for f in &c.files {
        relative(&f.path)?; relative(&f.url)?;
        if !allowed(&f.path) || !f.url.starts_with(&format!("files/{}/", c.release))
            || !seen.insert(f.path.to_ascii_lowercase()) || f.size > MAX_FILE || f.sha256.len() != 64
            || !f.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("Niedozwolony plik w manifeście: {}", f.path));
        }
        executable |= f.path == "Quaestor.exe";
        total = total.checked_add(f.size).ok_or("Zbyt duże wydanie")?;
    }
    if !executable || total > MAX_TOTAL { return Err("Niepełna lub zbyt duża aktualizacja".into()); }
    Ok(())
}
pub fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
pub fn hash(path: &Path) -> Result<String, String> {
    let mut input = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut digest = digest::Context::new(&digest::SHA256); let mut buf = [0u8; 65536];
    loop { let n = input.read(&mut buf).map_err(|e| e.to_string())?; if n == 0 { break; } digest.update(&buf[..n]); }
    Ok(hex(digest.finish().as_ref()))
}
pub fn check_file(path: &Path, file: &File) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == file.size)
        && hash(path).is_ok_and(|h| h.eq_ignore_ascii_case(&file.sha256))
}
/// Nie podążaj za dowiązaniami/junctionami na żadnym odcinku ścieżki docelowej.
pub fn safe_join(root: &Path, name: &str) -> Result<PathBuf, String> {
    let relative = relative(name)?; let mut target = root.to_path_buf();
    for part in relative.components() {
        target.push(part);
        if let Ok(metadata) = std::fs::symlink_metadata(&target) {
            let linked = metadata.file_type().is_symlink();
            #[cfg(windows)] let linked = { use std::os::windows::fs::MetadataExt; linked || metadata.file_attributes() & 0x400 != 0 };
            if linked { return Err("Aktualizacja nie zapisuje przez dowiązania ani junctiony".into()); }
        }
    }
    Ok(target)
}
