//! One-use, DPAPI-protected handoff to OpenSSH's password helper.
use crate::secrets;
use portable_pty::CommandBuilder;
use serde_json::{json, Value};
use std::{io::{Read, Write}, path::Path, time::{SystemTime, UNIX_EPOCH}};

const FILE_ENV: &str = "CPT_SSH_ASKPASS_FILE";
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }

pub fn configure(command: &mut CommandBuilder, directory: &mut Option<tempfile::TempDir>, username: &str, password: &str) -> Result<(), String> {
    if directory.is_none() { *directory = Some(tempfile::Builder::new().prefix("cpt-ssh-auth-").tempdir().map_err(|_| "Nie można przygotować logowania SSH.")?); }
    let file = directory.as_ref().unwrap().path().join("credential.dpapi");
    let protected = secrets::protect(&json!({"username":username,"password":password,"created":now()}).to_string())?;
    std::fs::write(&file, protected).map_err(|_| "Nie można zabezpieczyć hasła sesji SSH.")?;
    let executable = std::env::current_exe().map_err(|_| "Nie można odnaleźć pomocnika logowania SSH.")?;
    command.env("SSH_ASKPASS", executable);
    command.env("SSH_ASKPASS_REQUIRE", "force");
    command.env("CPT_SSH_ASKPASS_MODE", "1");
    command.env(FILE_ENV, file);
    Ok(())
}

fn take_password(file: &Path, prompt: &str) -> Result<String, ()> {
    if file.file_name().and_then(|name| name.to_str()) != Some("credential.dpapi") { return Err(()); }
    let mut bytes = Vec::new();
    std::fs::File::open(file).map_err(|_| ())?.take(16385).read_to_end(&mut bytes).map_err(|_| ())?;
    if bytes.len() > 16384 { return Err(()); }
    let raw = secrets::unprotect(&bytes).map_err(|_| ())?;
    let data: Value = serde_json::from_str(&raw).map_err(|_| ())?;
    let username = data["username"].as_str().ok_or(())?;
    let password = data["password"].as_str().ok_or(())?;
    let created = data["created"].as_u64().ok_or(())?;
    if now() < created || now().saturating_sub(created) > 90 || username.is_empty() || password.is_empty()
        || !prompt.starts_with(&format!("{username}@")) || !prompt.trim_end().ends_with("'s password:")
        || password.len() > 1000 || password.contains(['\r','\n','\0']) { return Err(()); }
    // Atomic claim prevents retries or concurrent helpers from returning the same credential twice.
    let used = file.with_file_name("credential.used");
    std::fs::rename(file, &used).map_err(|_| ())?;
    let _ = std::fs::remove_file(used);
    Ok(password.to_owned())
}

/// Called before initializing Tauri. Only OpenSSH receives this stdout; no GUI/log event is emitted.
pub fn cli() -> Option<i32> {
    if std::env::var("CPT_SSH_ASKPASS_MODE").as_deref() != Ok("1") { return None; }
    let result = (|| {
        let file = std::env::var_os(FILE_ENV).ok_or(())?;
        let prompt = std::env::args().nth(1).ok_or(())?;
        let password = take_password(Path::new(&file), &prompt)?;
        let mut stdout = std::io::stdout().lock();
        stdout.write_all(password.as_bytes()).and_then(|_| stdout.write_all(b"\n")).and_then(|_| stdout.flush()).map_err(|_| ())
    })();
    Some(if result.is_ok() { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protected_one_use_handoff_rejects_unrelated_prompts_and_expired_records() {
        let mut directory = None;
        let mut command = CommandBuilder::new("unused.exe");
        let password = "fixture-password-with spaces";
        configure(&mut command, &mut directory, "fixture", password).unwrap();
        let file = directory.as_ref().unwrap().path().join("credential.dpapi");
        assert!(!std::fs::read(&file).unwrap().windows(password.len()).any(|part| part == password.as_bytes()));
        assert!(!format!("{:?}", command.get_argv()).contains(password));
        assert!(take_password(&file, "Enter passphrase for key:").is_err());
        assert!(take_password(&file, "other@host's password: ").is_err());
        assert_eq!(take_password(&file, "fixture@host's password: ").unwrap(), password);
        assert!(take_password(&file, "fixture@host's password: ").is_err());
        std::fs::write(&file, secrets::protect(&json!({"username":"fixture","password":password,"created":now()-100}).to_string()).unwrap()).unwrap();
        assert!(take_password(&file, "fixture@host's password: ").is_err());
    }
}
