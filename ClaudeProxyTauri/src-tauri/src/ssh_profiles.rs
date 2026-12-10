use crate::store::{AppState, id, redact};
use rusqlite::{Connection, params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SshProfile {
    pub id: Option<String>,
    pub name: String,
    pub group: String,
    pub target: String,
    pub password: bool,
    #[serde(default)] pub password_present: bool,
    pub username: String,
    pub port: Option<u16>,
    pub host_key: String,
    /// Pełna ścieżka do klucza prywatnego OpenSSH (`ssh -i`). Pusta = hasło albo konfiguracja OpenSSH. Zapisywana jest tylko ścieżka, nie klucz.
    #[serde(default)] pub identity_file: String,
}

pub fn install(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS ssh_profiles(
        id TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE, group_name TEXT NOT NULL COLLATE NOCASE,
        target TEXT NOT NULL, password INTEGER NOT NULL, username TEXT NOT NULL,
        port INTEGER, host_key TEXT NOT NULL, UNIQUE(group_name,name));")?;
    let has_identity: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('ssh_profiles') WHERE name='identity_file')", [], |row| row.get(0))?;
    if !has_identity { db.execute_batch("ALTER TABLE ssh_profiles ADD COLUMN identity_file TEXT NOT NULL DEFAULT ''")?; }
    Ok(())
}

/// Ścieżka do klucza prywatnego: pusta albo bezwzględna ścieżka do istniejącego pliku (nie `.pub`).
pub fn valid_identity_file(value: &str) -> Result<String, String> {
    let value = value.trim().trim_matches('"');
    if value.is_empty() { return Ok(String::new()); }
    if value.len() > 1024 || value.chars().any(char::is_control) || value.starts_with('-') {
        return Err("Nieprawidłowa ścieżka do klucza prywatnego.".into());
    }
    let path = std::path::Path::new(value);
    if !path.is_absolute() { return Err("Podaj pełną ścieżkę do klucza prywatnego, np. C:\\Users\\nazwa\\.ssh\\id_ed25519.".into()); }
    if value.to_ascii_lowercase().ends_with(".pub") { return Err("Wskaż klucz prywatny, nie publiczny (.pub).".into()); }
    if !path.is_file() { return Err("Plik klucza prywatnego nie istnieje.".into()); }
    Ok(value.to_string())
}

pub fn valid_target(target: &str) -> bool {
    if target.is_empty() || target.len() > 253 || target.starts_with('-') {
        return false;
    }
    let mut parts = target.split('@');
    parts.by_ref().take(2).all(|part| {
        !part.is_empty() && !part.starts_with('-')
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-:".contains(&byte))
    }) && parts.next().is_none()
}

pub fn public_host_key(value: &str) -> Result<Option<(&str, &str)>, String> {
    let value = value.trim();
    if value.is_empty() { return Ok(None); }
    let mut fields = value.split_whitespace();
    let kind = fields.next().unwrap_or_default();
    let key = fields.next().unwrap_or_default();
    if !matches!(kind, "ssh-ed25519" | "ssh-rsa" | "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384" | "ecdsa-sha2-nistp521")
        || !(32..=8192).contains(&key.len()) || !key.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte)) {
        return Err("Wklej zweryfikowany publiczny klucz hosta, np. ssh-ed25519 AAAA…".into());
    }
    Ok(Some((kind, key)))
}

pub fn list(state: &AppState) -> Result<Vec<SshProfile>, String> {
    state.with_read(|db| {
        let mut stmt = db.prepare("SELECT p.id,p.name,p.group_name,p.target,p.password,p.username,p.port,p.host_key,s.key IS NOT NULL,p.identity_file
            FROM ssh_profiles p LEFT JOIN secrets s ON s.key='ssh-password:' || p.id ORDER BY p.group_name,p.name")?;
        let rows = stmt.query_map([], |row| Ok(SshProfile {
            id: Some(row.get(0)?), name: row.get(1)?, group: row.get(2)?, target: row.get(3)?,
            password: row.get(4)?, password_present: row.get(8)?, username: row.get(5)?, port: row.get(6)?, host_key: row.get(7)?, identity_file: row.get(9)?,
        }))?;
        rows.collect()
    })
}

pub fn save(state: &AppState, mut profile: SshProfile, credential: &str, clear_password: bool) -> Result<Vec<SshProfile>, String> {
    if credential.len() > 1000 || credential.contains(['\r','\n','\0']) { return Err("Hasło SSH: do 1000 bajtów, bez znaków nowej linii i NUL.".into()); }
    if !credential.is_empty() { profile.password = true; }
    let encrypted = if credential.is_empty() { None } else { Some(crate::secrets::protect(credential)?) };
    let name = profile.name.trim();
    let group = profile.group.trim();
    for label in [name, group] {
        if label.is_empty() || label.chars().count() > 80 || label.chars().any(char::is_control)
            || redact(label) != label {
            return Err("Podaj nazwę sesji i grupy, każdą do 80 znaków.".into());
        }
    }
    let target = profile.target.trim();
    let identity = valid_identity_file(&profile.identity_file)?;
    if profile.password && !identity.is_empty() { return Err("Wybierz jedno: logowanie hasłem albo kluczem prywatnym.".into()); }
    // Login jest używany przy haśle i przy kluczu prywatnym; przy konfiguracji OpenSSH wynika z aliasu.
    let username = if profile.password || !identity.is_empty() { profile.username.trim() } else { "" };
    let valid_username = !username.is_empty() && !username.starts_with('-') && username.len() <= 80
        && username.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
    if !valid_target(target) || redact(target)!=target || redact(username)!=username || (profile.password && !valid_username) || (!username.is_empty() && (target.contains('@') || !valid_username || !valid_target(&format!("{username}@{target}")))) {
        return Err("Podaj poprawny host lub alias SSH oraz użytkownika przy logowaniu hasłem.".into());
    }
    if profile.port == Some(0) { return Err("Port SSH musi mieć wartość od 1 do 65535.".into()); }
    let host_key = public_host_key(&profile.host_key)?.map(|(kind, key)| format!("{kind} {key}")).unwrap_or_default();
    let profile_id = profile.id.clone().unwrap_or_else(id);
    let result = state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        let previous = tx.query_row("SELECT target,username,port,host_key,password,identity_file FROM ssh_profiles WHERE id=?1", [&profile_id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<u16>>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?,r.get::<_,String>(5)?))).optional()?;
        let rebind = previous.as_ref().is_some_and(|old| old.0 != target || old.1 != username || old.2 != profile.port || old.3 != host_key || old.4 != profile.password || old.5 != identity);
        let values = params![profile_id, name, group, target, profile.password, username, profile.port, host_key, identity];
        let changed = if profile.id.is_some() {
            tx.execute("UPDATE ssh_profiles SET name=?2,group_name=?3,target=?4,password=?5,username=?6,port=?7,host_key=?8,identity_file=?9 WHERE id=?1", values)?
        } else {
            tx.execute("INSERT INTO ssh_profiles(id,name,group_name,target,password,username,port,host_key,identity_file) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)", values)?
        };
        let key = format!("ssh-password:{profile_id}");
        if clear_password || rebind || !profile.password { tx.execute("DELETE FROM secrets WHERE key=?1", [&key])?; }
        if changed > 0 { if let Some(bytes) = encrypted { tx.execute("INSERT INTO secrets(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key,bytes])?; } }
        tx.commit()?;
        Ok(changed)
    });
    match result {
        Ok(0) => return Err("Ten profil SSH został usunięty.".into()),
        Ok(_) => {}
        Err(error) if error.contains("UNIQUE constraint failed: ssh_profiles") => {
            return Err("Ta grupa zawiera już profil o tej nazwie.".into());
        }
        Err(error) => return Err(error),
    }
    let _ = state.log("info", "ssh", "profile_saved", "success", None, serde_json::json!({"id": profile_id}), "Zapisano profil SSH");
    list(state)
}

pub fn connection(state: &AppState, profile_id: &str) -> Result<(SshProfile, Option<String>), String> {
    let (profile, bytes) = state.with_db(|db| db.query_row("SELECT p.id,p.name,p.group_name,p.target,p.password,p.username,p.port,p.host_key,s.value,p.identity_file FROM ssh_profiles p LEFT JOIN secrets s ON s.key='ssh-password:' || p.id WHERE p.id=?1", [profile_id], |row| {
        let bytes:Option<Vec<u8>>=row.get(8)?;
        Ok((SshProfile { id:Some(row.get(0)?),name:row.get(1)?,group:row.get(2)?,target:row.get(3)?,password:row.get(4)?,username:row.get(5)?,port:row.get(6)?,host_key:row.get(7)?,password_present:bytes.is_some(),identity_file:row.get(9)? },bytes))
    }))?;
    let credential = bytes.map(|bytes| crate::secrets::unprotect(&bytes)).transpose()
        .map_err(|_| "Nie można odczytać zapisanego hasła SSH. Wpisz je ponownie na tym koncie Windows.".to_owned())?;
    Ok((profile,credential))
}

pub fn remove(state: &AppState, profile: &str) -> Result<Vec<SshProfile>, String> {
    let removed = state.with_db(|db| { let tx=db.unchecked_transaction()?; let removed=tx.execute("DELETE FROM ssh_profiles WHERE id=?1", [profile])?; tx.execute("DELETE FROM secrets WHERE key=?1", [format!("ssh-password:{profile}")])?; tx.commit()?; Ok(removed) })?;
    if removed > 0 {
        let _ = state.log("info", "ssh", "profile_removed", "success", None, serde_json::json!({"id": profile}), "Usunięto profil SSH");
    }
    list(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_encrypted_not_listed_and_bound_to_connection_identity() {
        let dir=tempfile::tempdir().unwrap();
        let state=AppState::open(&dir.path().join("test.sqlite3")).unwrap();
        let profile=SshProfile {id:None,name:"Fixture".into(),group:"Test".into(),target:"fixture.example".into(),password:false,password_present:false,username:"fixture".into(),port:Some(22),host_key:String::new(),identity_file:String::new()};
        let secret="fixture-only password ąćę";
        let rows=save(&state,profile,secret,false).unwrap();
        let mut profile=rows[0].clone();let id=profile.id.clone().unwrap();
        assert!(profile.password && profile.password_present);
        assert!(!serde_json::to_string(&rows).unwrap().contains(secret));
        let bytes=state.with_db(|db|db.query_row("SELECT value FROM secrets WHERE key=?1",[format!("ssh-password:{id}")],|r|r.get::<_,Vec<u8>>(0))).unwrap();
        assert!(!bytes.windows(secret.len()).any(|part|part==secret.as_bytes()));
        assert_eq!(connection(&state,&id).unwrap().1.as_deref(),Some(secret));
        profile.name="Renamed".into();save(&state,profile.clone(),"",false).unwrap();
        assert_eq!(connection(&state,&id).unwrap().1.as_deref(),Some(secret));
        profile.target="other.example".into();save(&state,profile.clone(),"",false).unwrap();
        assert!(!list(&state).unwrap()[0].password_present);
        save(&state,profile.clone(),secret,false).unwrap();
        save(&state,profile.clone(),"",true).unwrap();assert!(connection(&state,&id).unwrap().1.is_none());
        save(&state,profile,secret,false).unwrap();remove(&state,&id).unwrap();
        assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM secrets WHERE key=?1",[format!("ssh-password:{id}")],|r|r.get::<_,i64>(0))).unwrap(),0);
        assert_eq!(state.with_db(|db|db.query_row("SELECT count(*) FROM technical_logs WHERE message LIKE ?1 OR details_json LIKE ?1",[format!("%{secret}%")],|r|r.get::<_,i64>(0))).unwrap(),0);
    }

    #[test]
    fn private_key_path_and_login_are_saved_and_validated() {
        let dir=tempfile::tempdir().unwrap();
        let state=AppState::open(&dir.path().join("test.sqlite3")).unwrap();
        let key=dir.path().join("id_ed25519");std::fs::write(&key,"fixture").unwrap();
        let key=key.to_string_lossy().to_string();
        let profile=SshProfile {id:None,name:"Klucz".into(),group:"Test".into(),target:"host.example".into(),password:false,password_present:false,username:"deploy".into(),port:None,host_key:String::new(),identity_file:key.clone()};
        let rows=save(&state,profile.clone(),"",false).unwrap();
        assert_eq!(rows[0].identity_file,key);assert_eq!(rows[0].username,"deploy");assert!(!rows[0].password);
        let id=rows[0].id.clone().unwrap();
        assert_eq!(connection(&state,&id).unwrap().0.identity_file,key);
        // Hasło i klucz naraz, klucz publiczny, ścieżka względna i nieistniejący plik są odrzucane.
        assert!(save(&state,SshProfile{id:None,name:"B".into(),password:true,..profile.clone()},"",false).is_err());
        assert!(save(&state,SshProfile{id:None,name:"C".into(),identity_file:format!("{key}.pub"),..profile.clone()},"",false).is_err());
        assert!(save(&state,SshProfile{id:None,name:"D".into(),identity_file:"id_ed25519".into(),..profile.clone()},"",false).is_err());
        assert!(save(&state,SshProfile{id:None,name:"E".into(),identity_file:dir.path().join("brak").to_string_lossy().to_string(),..profile.clone()},"",false).is_err());
        // Bez klucza i hasła login nie jest zapisywany (alias OpenSSH).
        let plain=save(&state,SshProfile{id:Some(id),identity_file:String::new(),..profile},"",false).unwrap();
        assert!(plain[0].identity_file.is_empty() && plain[0].username.is_empty());
    }

    #[test]
    fn profiles_persist_by_group_and_can_be_updated_and_removed() {
        let path = std::env::temp_dir().join(format!("cpt-ssh-profiles-{}.sqlite3", id()));
        let state = AppState::open(&path).unwrap();
        let profile = SshProfile { id: None, name: "Dev".into(), group: "Linux".into(),
            target: "linux-dev".into(), password: true, password_present: false, username: "fixture".into(), port: Some(2222), host_key: String::new(), identity_file: String::new() };
        let first = save(&state, profile.clone(), "", false).unwrap();
        assert!(save(&state, profile.clone(), "", false).is_err());
        let mut second = profile;
        second.group = "Test".into();
        assert_eq!(save(&state, second, "", false).unwrap().len(), 2);
        drop(state);
        let state = AppState::open(&path).unwrap();
        let mut edited = list(&state).unwrap().remove(0);
        assert_eq!(edited.id, first[0].id);
        assert_eq!(edited.port, Some(2222));
        assert!(edited.password);
        assert_eq!(edited.username, "fixture");
        edited.name = "Dev SSH".into();
        assert_eq!(save(&state, edited, "", false).unwrap()[0].name, "Dev SSH");
        assert_eq!(remove(&state, first[0].id.as_deref().unwrap()).unwrap().len(), 1);
        drop(state);
        let _ = std::fs::remove_file(path);
    }
}
