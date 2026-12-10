use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{cell::Cell, path::Path, sync::{Arc, Condvar, Mutex, atomic::AtomicBool}};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

pub fn now() -> String { Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true) }
pub fn id() -> String { Uuid::new_v4().to_string() }
/// Jeden zapis `settings.config` naraz (odczyt → zmiana → zapis). Bez tego równoczesny zapis ustawień i wyglądu gubi jedną zmianę.
static SETTINGS_WRITE: Mutex<()> = Mutex::new(());
pub fn settings_guard() -> std::sync::MutexGuard<'static, ()> { SETTINGS_WRITE.lock().unwrap_or_else(|e| e.into_inner()) }
/// Maskuje sekrety przed zapisem (tokeny z prefiksem, hasła w przypisaniach, URL, Bearer, klucze PEM). Szczegóły: `redaction.rs`.
pub fn redact(s: &str) -> String { crate::redaction::redact(s) }

pub fn reported_model(value:&Value)->Option<String> {
    let model=value.as_str()?.trim();
    if model.is_empty() || model.len()>180 || !model.bytes().all(|b|b.is_ascii_alphanumeric() || b"/:._-".contains(&b)) || redact(model)!=model {
        return None;
    }
    Some(model.into())
}

fn provider_name(provider:&str)->&str {
    match provider { "openai"=>"OpenAI", "openrouter"=>"OpenRouter", "claude_code"=>"Claude Code", "codex"=>"Codex", _=>"AI Proxy" }
}

pub(crate) fn response_origin(provider:&str,model:Option<&str>)->String {
    let name=provider_name(provider);
    match model {
        Some(model)=>format!("{name} · {model}"),
        None=>name.to_string(),
    }
}

fn valid_provider(provider:&str)->bool { matches!(provider,"claude"|"openrouter"|"openai"|"claude_code"|"codex") }

pub(crate) fn install_provider_schema(db:&Connection)->rusqlite::Result<()> {
    let tx=rusqlite::Transaction::new_unchecked(db,rusqlite::TransactionBehavior::Immediate)?;
    let legacy=tx.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='conversation_provider'",[],|r|r.get::<_,String>(0)).optional()?
        .is_some_and(|sql|sql.contains("CHECK(provider='openrouter')"));
    if legacy { tx.execute_batch("ALTER TABLE conversation_provider RENAME TO conversation_provider_legacy;")?; }
    tx.execute_batch("CREATE TABLE IF NOT EXISTS conversation_provider(conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE, provider TEXT NOT NULL CHECK(provider IN ('claude','openrouter','openai')));
        CREATE TABLE IF NOT EXISTS message_provider(message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, provider TEXT NOT NULL);")?;
    if legacy {
        tx.execute_batch("INSERT INTO conversation_provider SELECT * FROM conversation_provider_legacy; DROP TABLE conversation_provider_legacy;")?;
    }
    let has_model:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('message_provider') WHERE name='model')",[],|r|r.get(0))?;
    if !has_model { tx.execute_batch("ALTER TABLE message_provider ADD COLUMN model TEXT;")?; }
    let has_ssh_grant:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('tool_runs') WHERE name='ssh_grant')",[],|r|r.get(0))?;
    if !has_ssh_grant { tx.execute_batch("ALTER TABLE tool_runs ADD COLUMN ssh_grant TEXT;")?; }
    let has_browser_grant:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('tool_runs') WHERE name='browser_grant')",[],|r|r.get(0))?;
    if !has_browser_grant { tx.execute_batch("ALTER TABLE tool_runs ADD COLUMN browser_grant TEXT;")?; }
    let has_diagnostic:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('tool_runs') WHERE name='diagnostic')",[],|r|r.get(0))?;
    if !has_diagnostic { tx.execute_batch("ALTER TABLE tool_runs ADD COLUMN diagnostic INTEGER NOT NULL DEFAULT 0;")?; }
    tx.commit()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub proxy_url: String, pub theme: String, pub shell: String,
    pub timeout_seconds: u64, pub retention_days: u64, pub token_present: bool,
    pub default_working_directory: String,
    /// Motyw kolorów: `default` albo id włączonej wtyczki `theme`.
    pub color_theme: String,
    /// Język interfejsu: `pl` albo id włączonej wtyczki `language`.
    pub language: String,
}
impl Default for Settings {
    fn default() -> Self { Self { proxy_url:String::new(),theme:"system".into(),shell:"auto".into(),timeout_seconds:60,retention_days:30,token_present:false,default_working_directory:String::new(),color_theme:"default".into(),language:"pl".into() } }
}
pub struct Active { pub conversation_id: String, pub cancel: Arc<AtomicBool> }
const READERS: usize = 3;

thread_local! {
    /// Czy bieżący wątek trzyma połączenie zapisujące (`with_db`). Zagnieżdżone `with_db` zwraca błąd zamiast zakleszczenia.
    static HOLDS_DB: Cell<bool> = const { Cell::new(false) };
}

/// Pula połączeń tylko do odczytu (`query_only`). W trybie WAL odczyty nie czekają na zapis i odwrotnie.
pub struct ReadPool { idle: Mutex<Vec<Connection>>, ready: Condvar }

/// Zdejmuje znacznik „wątek trzyma połączenie zapisu” także po panice w domknięciu.
struct HoldsDb;
impl Drop for HoldsDb { fn drop(&mut self) { HOLDS_DB.with(|flag|flag.set(false)); } }

/// Pożyczone połączenie odczytu; `Drop` oddaje je do puli i budzi czekającego (również po panice).
struct ReadLease<'a> { pool: &'a ReadPool, db: Option<Connection> }
impl Drop for ReadLease<'_> {
    fn drop(&mut self) {
        if let Some(db)=self.db.take() {
            self.pool.idle.lock().unwrap_or_else(|poisoned|poisoned.into_inner()).push(db);
            self.pool.ready.notify_one();
        }
    }
}

fn configure(db:&Connection, query_only:bool)->Result<(),String> {
    db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e|e.to_string())?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;").map_err(|e|e.to_string())?;
    if query_only { db.execute_batch("PRAGMA query_only=1;").map_err(|e|e.to_string())?; }
    Ok(())
}

pub struct AppState {
    /// Jedyne połączenie zapisujące. Serializuje zapisy tak jak dotąd; odczyty idą przez `readers`.
    pub db: Mutex<Connection>, pub db_path: String, pub run_id: String,
    pub readers: ReadPool,
    pub active: Mutex<Option<Active>>, pub app: Mutex<Option<AppHandle>>,
    pub notices: crate::notices::Notices,
    pub client: reqwest::Client,
    proxy_access: tokio::sync::RwLock<()>,
    pub log_buffer: Mutex<Vec<Value>>,
    pub browser: crate::browser::BrowserSession,
    pub runtime: crate::task_runtime::Runtime,
    pub ssh_terminal: crate::ssh_terminal::TerminalSessions,
    pub claude_code: crate::claude_code::Sessions,
    pub codex: crate::codex::Sessions,
    pub agent_approvals: crate::agent_runtime::Approvals,
}
impl AppState {
    pub fn open(path: &Path) -> Result<Self,String> {
        Self::open_internal(path,true)
    }
    pub fn open_for_configuration(path:&Path)->Result<Self,String>{Self::open_internal(path,false)}
    fn open_internal(path:&Path,recover:bool)->Result<Self,String>{
        if let Some(p) = path.parent() { std::fs::create_dir_all(p).map_err(|e|e.to_string())?; }
        let db = Connection::open(path).map_err(|e|e.to_string())?;
        configure(&db,false)?;
        // WAL: czytelnicy nie blokują pisarza. Gdy system plików nie wspiera WAL, zostaje tryb DELETE (odczyty czekają na zapis).
        let journal_mode=db.query_row("PRAGMA journal_mode=WAL",[],|r|r.get::<_,String>(0)).unwrap_or_else(|_|"delete".into()).to_lowercase();
        let migrated=crate::migrations::apply(&db)?;
        let mut idle=Vec::with_capacity(READERS);
        for _ in 0..READERS {
            let reader=Connection::open(path).map_err(|e|e.to_string())?;
            configure(&reader,true)?;
            idle.push(reader);
        }
        let readers=ReadPool { idle:Mutex::new(idle), ready:Condvar::new() };
        let state= Self {db:Mutex::new(db),readers,db_path:path.to_string_lossy().into(),run_id:id(),active:Mutex::new(None),app:Mutex::new(None),notices:crate::notices::Notices::default(),client:reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(std::time::Duration::from_secs(10)).build().map_err(|e|e.to_string())?,log_buffer:Mutex::new(vec![]),proxy_access:tokio::sync::RwLock::new(()),browser:crate::browser::BrowserSession::default(),
            runtime:crate::task_runtime::Runtime::default(),
            ssh_terminal: crate::ssh_terminal::TerminalSessions::default(), claude_code: crate::claude_code::Sessions::default(), codex: crate::codex::Sessions::default(), agent_approvals: crate::agent_runtime::Approvals::default()};
        if !migrated.applied.is_empty() {
            state.log("info","app","migration","success",None,json!({"from":migrated.from,"to":crate::migrations::CURRENT,"applied":migrated.applied,"journal_mode":journal_mode}),"Zaktualizowano schemat bazy")?;
        } else if migrated.newer_than_app {
            state.log("warning","app","migration","skipped",None,json!({"database_version":migrated.from,"app_version":crate::migrations::CURRENT}),"Baza pochodzi z nowszej wersji aplikacji; otwarto bez migracji")?;
        }
        if recover {state.with_db(|db| {
            db.execute("UPDATE messages SET status='interrupted' WHERE status='pending'",[])?;
            let interrupted=db.execute("UPDATE tool_runs SET status='interrupted' WHERE status IN ('running','pending_approval')",[])?;
            Ok(interrupted)
        }).and_then(|n| state.log("info","app","startup","success",None,json!({"interrupted_actions":n}),"Uruchomiono aplikację"))?;
        crate::usage::recover(&state)?;crate::jobs::recover(&state)?;
        crate::task_runtime::recover(&state)?;crate::debate::recover(&state)?;crate::stage_plan::recover(&state)?;
        state.with_db(|db|db.execute("UPDATE app_actions SET status='interrupted' WHERE status IN ('running','pending_approval')",[]))?;
        state.prune()?;}
        Ok(state)
    }
    /// Połączenie zapisujące (jedno, za mutexem). Zagnieżdżone wywołanie z tego samego wątku kończy się błędem,
    /// a nie zakleszczeniem; `log()` w takiej sytuacji buforuje wpis.
    pub fn with_db<T>(&self,f:impl FnOnce(&Connection)->rusqlite::Result<T>)->Result<T,String> {
        if HOLDS_DB.with(Cell::get) { return Err("Zagnieżdżone with_db w tym samym wątku: przenieś wywołanie poza domknięcie.".into()); }
        // Zatrucie mutexa (panika w innym domknięciu) nie może blokować bazy do restartu: otwarta transakcja zostaje wycofana przy zrzuceniu `Transaction`.
        let db=self.db.lock().unwrap_or_else(|poisoned|poisoned.into_inner());
        HOLDS_DB.with(|flag|flag.set(true));
        let _flag=HoldsDb;
        let result=f(&db);
        result.map_err(|e|format!("SQLite: {}",e))
    }
    /// Połączenie tylko do odczytu z puli. Nie blokuje zapisu i nie czeka na niego (WAL). Zapis przez nie kończy się błędem SQLite.
    /// Połączenie wraca do puli także przy panice w domknięciu (`ReadLease`).
    pub fn with_read<T>(&self,f:impl FnOnce(&Connection)->rusqlite::Result<T>)->Result<T,String> {
        let lease={
            let mut idle=self.readers.idle.lock().unwrap_or_else(|poisoned|poisoned.into_inner());
            loop {
                if let Some(db)=idle.pop() { break ReadLease{pool:&self.readers,db:Some(db)}; }
                idle=self.readers.ready.wait(idle).unwrap_or_else(|poisoned|poisoned.into_inner());
            }
        };
        f(lease.db.as_ref().expect("połączenie odczytu")).map_err(|e|format!("SQLite: {}",e))
    }
    pub fn emit(&self,event:&str,payload:Value) { if let Ok(a)=self.app.lock() {if let Some(a)=a.as_ref() {let _=a.emit(event,payload);}} }
    pub fn changed(&self) {self.emit("data_changed",json!(null));}
    // Siedem pól wpisu dziennika; ok. 120 wywołań w całej aplikacji, więc bez struktury (osobna, duża zmiana bez zysku w działaniu).
    #[allow(clippy::too_many_arguments)]
    pub fn log(&self,level:&str,category:&str,action:&str,status:&str,conv:Option<&str>,details:Value,message:&str)->Result<(),String> {
        let event=json!({"timestamp_utc":now(),"run_id":self.run_id,"level":level,"category":category,"action":action,"status":status,"conversation_id":conv,"message":redact(message),"details_json":redact(&details.to_string())});
        let mut buffer=self.log_buffer.lock().map_err(|_|"Blokada kolejki logów")?;
        if HOLDS_DB.with(Cell::get) {
            // Log z wnętrza with_db: odkładamy do bufora, zapisze go następny log spoza domknięcia.
            if buffer.len()>=500 {buffer.remove(0);}
            buffer.push(event);
            return Ok(());
        }
        let write = self.with_db(|db| {
            let tx=db.unchecked_transaction()?;
            for e in buffer.iter().chain(std::iter::once(&event)) {
                tx.execute("INSERT INTO technical_logs(timestamp_utc,run_id,level,category,action,status,conversation_id,message,details_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![e["timestamp_utc"].as_str(),e["run_id"].as_str(),e["level"].as_str(),e["category"].as_str(),e["action"].as_str(),e["status"].as_str(),e["conversation_id"].as_str(),e["message"].as_str(),e["details_json"].as_str()])?;
            }
            tx.commit()
        });
        match write {
            Ok(())=> {buffer.clear();drop(buffer);self.emit("log_added",json!(null));Ok(())},
            Err(e)=> {if buffer.len()>=500 {buffer.remove(0);}buffer.push(event);drop(buffer);self.emit("storage_error",json!({"message":e}));Err(e)}
        }
    }
    pub fn settings(&self)->Result<Settings,String> {
        self.with_read(|db| {
            let s=db.query_row("SELECT value FROM settings WHERE key='config'",[],|r|r.get::<_,String>(0));
            let mut settings=s.ok().and_then(|s|serde_json::from_str::<Settings>(&s).ok()).unwrap_or_default();
            settings.token_present=db.query_row("SELECT count(*) FROM secrets WHERE key='proxy_token'",[],|r|r.get::<_,i64>(0))?>0;
            Ok(settings)
        })
    }
    pub fn proxy_enabled(&self)->Result<bool,String> {
        self.with_read(|db|db.query_row("SELECT value FROM settings WHERE key='proxy_enabled'",[],|r|r.get::<_,String>(0))
            .optional().map(|value|value.as_deref()!=Some("0")))
    }
    pub async fn proxy_access(&self)->Result<tokio::sync::RwLockReadGuard<'_,()>,String> {
        let permit=self.proxy_access.read().await;
        if !self.proxy_enabled()? { return Err("AI Proxy jest wyłączony.".into()); }
        Ok(permit)
    }
    pub fn set_proxy_enabled(&self,enabled:bool)->Result<(),String> {
        let active=self.active.lock().map_err(|_|"Blokada zadania")?;
        if active.is_some() { return Err("Zakończ aktywne zadanie przed zmianą stanu AI Proxy.".into()); }
        let permit=self.proxy_access.try_write().map_err(|_|"Poczekaj na zakończenie sprawdzania AI Proxy.")?;
        self.with_db(|db|db.execute("INSERT INTO settings(key,value) VALUES('proxy_enabled',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [if enabled {"1"} else {"0"}]))?;
        drop(permit);
        drop(active);
        let _=self.log("info","settings","proxy_enabled","success",None,json!({"enabled":enabled}),
            if enabled {"Włączono AI Proxy"} else {"Wyłączono AI Proxy"});
        self.changed();
        Ok(())
    }
    /// Globalne „Wykonuj zawsze”: interfejs zatwierdza propozycje PowerShell bez pytania. Domyślnie wyłączone.
    pub fn auto_approve_powershell(&self)->Result<bool,String> {
        self.with_read(|db|db.query_row("SELECT value FROM settings WHERE key='auto_approve_powershell'",[],|r|r.get::<_,String>(0))
            .optional().map(|value|value.as_deref()==Some("1")))
    }
    pub fn set_auto_approve_powershell(&self,enabled:bool)->Result<(),String> {
        self.with_db(|db|db.execute("INSERT INTO settings(key,value) VALUES('auto_approve_powershell',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [if enabled {"1"} else {"0"}]))?;
        let _=self.log("info","settings","auto_approve_powershell","success",None,json!({"enabled":enabled}),
            if enabled {"Włączono globalne wykonywanie PowerShell bez zatwierdzania"} else {"Wyłączono globalne wykonywanie PowerShell bez zatwierdzania"});
        self.changed();
        Ok(())
    }
    /// Zgoda całej rozmowy, ustawiana wyłącznie przez desktopowe IPC.
    pub fn conversation_auto_approvals(&self)->Result<Vec<String>,String> {
        self.with_read(|db| {
            let mut stmt=db.prepare("SELECT c.id FROM conversations c JOIN settings s ON s.key='conversation_auto_approve:'||c.id WHERE s.value='1' AND c.archived=0 ORDER BY c.id")?;
            let rows=stmt.query_map([],|r|r.get(0))?.collect();
            rows
        })
    }
    pub fn set_conversation_auto_approve(&self,id:&str,enabled:bool)->Result<(),String> {
        self.with_db(|db| {
            let tx=db.unchecked_transaction()?;
            let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived=0)",[id],|r|r.get(0))?;
            if !exists { return Err(rusqlite::Error::QueryReturnedNoRows); }
            tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![format!("conversation_auto_approve:{id}"),if enabled {"1"} else {"0"}])?;
            tx.commit()
        })?;
        let _=self.log("info","settings","conversation_auto_approve","success",Some(id),json!({"enabled":enabled}),"Zmieniono automatyczne zatwierdzanie rozmowy");
        Ok(())
    }
    pub fn token_for_url(&self,url:&str)->Result<String,String> {
        if url.trim().is_empty() {return Err(crate::core::PROXY_URL_MISSING.into());}
        let bytes=self.with_db(|db|db.query_row("SELECT s.value FROM secrets s JOIN settings o ON o.key='token_origin' WHERE s.key='proxy_token' AND o.value=?1",[url],|r|r.get::<_,Vec<u8>>(0))).map_err(|_|"Uzupełnij token dla bieżącego adresu proxy w ustawieniach".to_string())?;
        crate::secrets::unprotect(&bytes)
    }
    pub fn set_token(&self,token:&str)->Result<(),String> {
        if !token.starts_with("cp_") || token.len()<15 || token.len()>256 || !token.chars().all(|c|c.is_ascii_alphanumeric()||c=='_'||c=='-') {return Err("Nieprawidłowy format tokenu projektu".into());}
        let bytes=crate::secrets::protect(token)?;
        let origin=self.settings()?.proxy_url;
        self.with_db(|db|{let tx=db.unchecked_transaction()?;
            tx.execute("INSERT INTO secrets(key,value) VALUES('proxy_token',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[bytes])?;
            tx.execute("INSERT INTO settings(key,value) VALUES('token_origin',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[origin])?;
            tx.commit()})
    }
    pub fn prune(&self)->Result<(),String> {
        let days=self.settings()?.retention_days.clamp(1,365);
        let cutoff=(Utc::now()-chrono::Duration::days(days as i64)).to_rfc3339();
        self.with_db(|db| {
            db.execute("DELETE FROM technical_logs WHERE timestamp_utc < ?1",[cutoff])?;
            db.execute("DELETE FROM technical_logs WHERE id NOT IN (SELECT id FROM technical_logs ORDER BY id DESC LIMIT 100000)",[])?;
            Ok(())
        })
    }
    pub fn conversations(&self,search:&str,archived:bool)->Result<Value,String> {
        self.with_read(|db| {
            let mut stmt=db.prepare("SELECT c.id,c.title,c.updated_at,c.pinned,c.archived,c.working_directory,c.mode,coalesce(p.provider,'claude'),c.folder_id,c.sort_order FROM conversations c LEFT JOIN conversation_provider p ON p.conversation_id=c.id WHERE c.archived=?1 AND c.title LIKE ?2 ORDER BY c.pinned DESC,c.sort_order,c.updated_at DESC")?;
            let rows=stmt.query_map(params![archived,format!("%{}%",search)], |r|Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"updated_at":r.get::<_,String>(2)?,"pinned":r.get::<_,bool>(3)?,"archived":r.get::<_,bool>(4)?,"working_directory":r.get::<_,String>(5)?,"mode":r.get::<_,String>(6)?,"provider":r.get::<_,String>(7)?,"folder_id":r.get::<_,Option<String>>(8)?,"sort_order":r.get::<_,f64>(9)?})))?;
            Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
        })
    }
    pub fn prompts(&self)->Result<Value,String> {
        self.with_read(|db| {let mut stmt=db.prepare("SELECT id,title,content FROM prompts ORDER BY updated_at DESC")?;
            let rows=stmt.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"content":r.get::<_,String>(2)?})))?;
            Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))})
    }
    pub fn provider(&self,conv:&str)->Result<String,String> {
        self.with_read(|db|db.query_row("SELECT provider FROM conversation_provider WHERE conversation_id=?1",[conv],|row|row.get::<_,String>(0)).optional())
            .map(|value|value.unwrap_or_else(||"claude".into()))
    }
    pub fn change_provider(&self,conv:&str,provider:&str)->Result<(),String> {
        if !valid_provider(provider) { return Err("Nieznany dostawca czatu.".into()); }
        let active=self.active.lock().map_err(|_|"Blokada zadania")?;
        if active.as_ref().is_some_and(|active|active.conversation_id==conv) {
            return Err("Poczekaj na zakończenie rozmowy przed zmianą dostawcy.".into());
        }
        if provider=="claude" && !self.proxy_enabled()? { return Err("AI Proxy jest wyłączony.".into()); }
        let previous=self.provider(conv)?;
        if provider==previous { return Ok(()); }
        let effective_previous=if previous=="claude" && !self.proxy_enabled()? {
            crate::openrouter::alternative(self)?.key()
        } else { &previous };
        let changed=self.with_db(|db| {
            let tx=db.unchecked_transaction()?;
            let available:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived=0) AND NOT EXISTS(SELECT 1 FROM tool_runs WHERE conversation_id=?1 AND status IN ('pending_approval','running')) AND NOT EXISTS(SELECT 1 FROM app_actions WHERE conversation_id=?1 AND status IN ('pending_approval','running'))",
                [conv],|row|row.get(0))?;
            if !available { return Ok(false); }
            tx.execute("INSERT OR IGNORE INTO message_provider(message_id,provider) SELECT id,?2 FROM messages WHERE conversation_id=?1",params![conv,previous])?;
            tx.execute("INSERT INTO conversation_provider(conversation_id,provider) VALUES(?1,?2) ON CONFLICT(conversation_id) DO UPDATE SET provider=excluded.provider",params![conv,provider])?;
            let time=now();
            tx.execute("UPDATE conversations SET updated_at=?2 WHERE id=?1",params![conv,time])?;
            let notice=format!("Zmieniono dostawcę z {} na {}. Kolejne pytanie trafi do {}.",provider_name(effective_previous),provider_name(provider),provider_name(provider));
            tx.execute("INSERT INTO messages(id,conversation_id,role,content,status,created_at) VALUES(?1,?2,'notice',?3,'success',?4)",params![id(),conv,notice,time])?;
            tx.commit()?;
            Ok(true)
        })?;
        if !changed { return Err("Rozmowa jest niedostępna lub ma działanie oczekujące na zatwierdzenie.".into()); }
        drop(active);
        self.log("info","history","provider_changed","success",Some(conv),json!({"from":effective_previous,"to":provider}),"Zmieniono dostawcę rozmowy")?;
        self.changed();
        Ok(())
    }
    pub fn create(&self)->Result<Value,String> { self.create_with_provider("claude") }
    pub fn create_with_provider(&self,provider:&str)->Result<Value,String> {
        if !valid_provider(provider) { return Err("Nieznany dostawca czatu.".into()); }
        let provider=if provider=="claude" && !self.proxy_enabled()? { crate::openrouter::alternative(self)?.key() } else { provider };
        let id=id();let time=now();
        self.with_db(|db| {
            let tx=db.unchecked_transaction()?;
            tx.execute("INSERT INTO conversations(id,title,created_at,updated_at,sort_order) VALUES(?1,'Nowa rozmowa',?2,?2,(SELECT coalesce(min(sort_order),0)-1 FROM conversations))",params![id,time])?;
            if provider!="claude" { tx.execute("INSERT INTO conversation_provider(conversation_id,provider) VALUES(?1,?2)",params![id,provider])?; }
            tx.commit()
        })?;
        self.log("info","history","conversation_created","success",Some(&id),json!({}),"Utworzono rozmowę")?;
        self.changed();
        Ok(json!({"id":id,"title":"Nowa rozmowa","updated_at":time,"pinned":false,"archived":false,"working_directory":"","mode":"chat","provider":provider,"folder_id":null}))
    }
    pub fn messages(&self,conv:&str)->Result<Value,String> {
        self.with_read(|db| {
            let mut stmt=db.prepare("SELECT m.id,m.role,m.content,m.status,m.created_at,t.id,t.explanation,t.script,t.working_directory,t.status,t.stdout,t.stderr,t.exit_code,a.id,a.explanation,a.operation_json,a.status,coalesce(mp.provider,cp.provider,'claude'),mp.model,t.ssh_grant IS NOT NULL,t.browser_grant IS NOT NULL,t.diagnostic,coalesce(t.kind,'') FROM messages m LEFT JOIN message_provider mp ON mp.message_id=m.id LEFT JOIN conversation_provider cp ON cp.conversation_id=m.conversation_id LEFT JOIN tool_runs t ON t.message_id=m.id LEFT JOIN app_actions a ON a.message_id=m.id WHERE m.conversation_id=?1 ORDER BY m.rowid")?;
            let rows=stmt.query_map([conv],|r| {
                let action_id=r.get::<_,Option<String>>(5)?;
                let action= if let Some(id)=action_id {json!({"type":if matches!(r.get::<_,String>(22)?.as_str(),"claude_code_tool"|"codex_tool"|"delegate"|"debate_read") {r.get::<_,String>(22)?}else if r.get::<_,bool>(21)? {"diagnostics".into()}else if r.get::<_,bool>(20)? {"browser_click".into()}else if r.get::<_,bool>(19)? {"ssh_session".into()}else{"powershell".to_string()},"id":id,"explanation":r.get::<_,String>(6)?,"script":r.get::<_,String>(7)?,"working_directory":r.get::<_,String>(8)?,"status":r.get::<_,String>(9)?,"stdout":r.get::<_,String>(10)?,"stderr":r.get::<_,String>(11)?,"exit_code":r.get::<_,Option<i32>>(12)?,"terminal":r.get::<_,String>(22)?.strip_prefix("terminal:").map(str::to_string),"ssh_alias":if !r.get::<_,bool>(19)? && !r.get::<_,bool>(20)? && r.get::<_,String>(9)?=="success" && r.get::<_,Option<i32>>(12)?==Some(0) {
                    crate::project_memory::ssh_candidate(&r.get::<_,String>(7)?).map(str::to_owned)
                } else {None}})}else if let Some(id)=r.get::<_,Option<String>>(13)? {json!({"type":"app_config","id":id,"explanation":r.get::<_,String>(14)?,"operation":serde_json::from_str::<Value>(&r.get::<_,String>(15)?).unwrap_or(Value::Null),"status":r.get::<_,String>(16)?})}else{Value::Null};
                Ok(json!({"id":r.get::<_,String>(0)?,"conversation_id":conv,"role":r.get::<_,String>(1)?,"content":r.get::<_,String>(2)?,"status":r.get::<_,String>(3)?,"created_at":r.get::<_,String>(4)?,"action":action,"provider":r.get::<_,String>(17)?,"model":r.get::<_,Option<String>>(18)?}))
            })?;
            Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
        }).and_then(|mut value|{crate::images::annotate(self,conv,&mut value)?;Ok(value)})
    }
    pub fn append(&self,conv:&str,role:&str,content:&str,status:&str)->Result<String,String> {
        self.append_provider(conv,role,content,status,None,None)
    }
    pub fn append_provider(&self,conv:&str,role:&str,content:&str,status:&str,provider:Option<&str>,model:Option<&str>)->Result<String,String> {
        let id=id();let time=now();let content=redact(content);
        self.with_db(|db| {let tx=db.unchecked_transaction()?;
            tx.execute("INSERT INTO messages(id,conversation_id,role,content,status,created_at) VALUES(?1,?2,?3,?4,?5,?6)",params![id,conv,role,content,status,time])?;
            if let Ok(task)=crate::reliability::TASK_ID.try_with(Clone::clone) {
                tx.execute("INSERT OR IGNORE INTO runtime_message_tasks(message_id,task_id) SELECT ?1,?2 WHERE EXISTS(SELECT 1 FROM runtime_tasks WHERE id=?2)",params![id,task])?;
                if role=="user" {crate::task_contract::bind_db(&tx,&task,conv,&id,&content)?;}
            }
            if let Some(provider)=provider {
                tx.execute("INSERT INTO message_provider(message_id,provider,model) VALUES(?1,?2,?3)",params![id,provider,model])?;
            }
            tx.execute("UPDATE conversations SET updated_at=?2 WHERE id=?1",params![conv,time])?;
            tx.commit()})?;self.changed();Ok(id)
    }
    pub fn transcript(&self,conv:&str)->Result<String,String> {
        crate::context_budget::assemble(self,conv,None,0).map(|assembly|assembly.transcript)
    }
}

#[cfg(test)] mod tests {
    #[test] fn panic_inside_with_db_and_with_read_does_not_lock_the_database() {
        let dir=tempfile::tempdir().unwrap();let state=AppState::open(&dir.path().join("poison.sqlite3")).unwrap();
        // Panika w zapisie zatruwa mutex; kolejne wywołania muszą działać, a znacznik zagnieżdżenia być zdjęty.
        let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{let _:Result<(),String>=state.with_db(|_|{panic!("test")});}));
        assert_eq!(state.with_db(|db|db.query_row("SELECT 1",[],|r|r.get::<_,i64>(0))).unwrap(),1);
        // Więcej paniek w odczycie niż połączeń w puli: żadne połączenie nie może zginąć.
        for _ in 0..READERS+2 { let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{let _:Result<(),String>=state.with_read(|_|{panic!("test")});})); }
        assert_eq!(state.with_read(|db|db.query_row("SELECT 2",[],|r|r.get::<_,i64>(0))).unwrap(),2);
        assert_eq!(state.readers.idle.lock().unwrap().len(),READERS);
    }
    use super::*;
    #[test] fn conversation_approval_persists_and_is_scoped_and_revocable() {
        let dir=tempfile::tempdir().unwrap(); let path=dir.path().join("approval.sqlite3");
        let state=AppState::open(&path).unwrap();
        let a=state.create().unwrap()["id"].as_str().unwrap().to_string();
        let b=state.create().unwrap()["id"].as_str().unwrap().to_string();
        assert!(state.conversation_auto_approvals().unwrap().is_empty());
        state.set_conversation_auto_approve(&a,true).unwrap();
        assert_eq!(state.conversation_auto_approvals().unwrap(),vec![a.clone()]);
        assert!(state.set_conversation_auto_approve("missing",true).is_err());
        drop(state);
        let state=AppState::open(&path).unwrap();
        assert_eq!(state.conversation_auto_approvals().unwrap(),vec![a.clone()]);
        state.set_conversation_auto_approve(&b,true).unwrap();
        state.set_conversation_auto_approve(&a,false).unwrap();
        assert_eq!(state.conversation_auto_approvals().unwrap(),vec![b.clone()]);
        state.with_db(|db|db.execute("UPDATE conversations SET archived=1 WHERE id=?1",[&b])).unwrap();
        assert!(state.conversation_auto_approvals().unwrap().is_empty());
        assert!(state.set_conversation_auto_approve(&b,true).is_err());
    }
    #[test] fn persistence_and_redaction() {
        let path=std::env::temp_dir().join(format!("claude-store-{}.sqlite3",id()));
        let state=AppState::open(&path).unwrap();let c=state.create().unwrap();let cid=c["id"].as_str().unwrap();
        state.append(cid,"user","Token cp_this_is_a_fake_token_12345","success").unwrap();
        state.log("error","proxy","test","error",Some(cid),json!({"note":"cp_another_fake_token_123456"}),"test").unwrap();
        assert!(!state.messages(cid).unwrap().to_string().contains("cp_this"));
        drop(state);let reopened=AppState::open(&path).unwrap();assert_eq!(reopened.messages(cid).unwrap().as_array().unwrap().len(),1);
        drop(reopened);std::fs::remove_file(path).unwrap();
    }
    #[test] fn large_tool_result_keeps_latest_context() {
        let path=std::env::temp_dir().join(format!("claude-context-{}.sqlite3",id()));
        let state=AppState::open(&path).unwrap();let c=state.create().unwrap();let cid=c["id"].as_str().unwrap();
        state.append(cid,"user","USER_TASK_SENTINEL","success").unwrap();let message=state.append(cid,"assistant","Read disk status","success").unwrap();
        state.with_db(|db|db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,stdout,stderr) VALUES(?1,?2,?3,'test',?4,'','success',1,?5,?6,?6)",params![id(),message,cid,"x".repeat(99000),now(),"RESULT_SENTINEL".repeat(80000)])).unwrap();
        let transcript=state.transcript(cid).unwrap();assert!(transcript.contains("USER_TASK_SENTINEL"));assert!(transcript.contains("RESULT_SENTINEL"));assert!(transcript.chars().count()<100000);
        drop(state);std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn nested_with_db_fails_instead_of_deadlocking_and_readers_cannot_write() {
        let path=std::env::temp_dir().join(format!("cpt-store-nested-{}.sqlite3",id()));
        let state=AppState::open(&path).unwrap();
        let mode=state.with_db(|db|db.query_row("PRAGMA journal_mode",[],|r|r.get::<_,String>(0))).unwrap();
        assert_eq!(mode.to_lowercase(),"wal");
        let before=state.with_db(|db|db.query_row("SELECT count(*) FROM technical_logs",[],|r|r.get::<_,i64>(0))).unwrap();
        state.with_db(|db| {
            assert!(state.with_db(|_|Ok(())).unwrap_err().contains("Zagnieżdżone"));
            // Log z wnętrza domknięcia nie blokuje: trafia do bufora.
            state.log("info","test","nested","success",None,json!({}),"z wnętrza with_db").unwrap();
            db.execute("INSERT INTO prompts(id,title,content,updated_at) VALUES('p1','t','c','now')",[])
        }).unwrap();
        state.log("info","test","after","success",None,json!({}),"po with_db").unwrap();
        let after=state.with_db(|db|db.query_row("SELECT count(*) FROM technical_logs",[],|r|r.get::<_,i64>(0))).unwrap();
        assert_eq!(after,before+2,"zbuforowany wpis ma trafić do bazy przy następnym logu");
        assert_eq!(state.prompts().unwrap().as_array().unwrap().len(),1,"czytelnik widzi zatwierdzony zapis");
        assert!(state.with_read(|db|db.execute("DELETE FROM prompts",[])).unwrap_err().contains("readonly"));
        // Czytelnik nie czeka na trwającą transakcję zapisu (WAL).
        let (tx,rx)=std::sync::mpsc::channel();
        state.with_db(|db| {
            let t=db.unchecked_transaction()?;
            t.execute("INSERT INTO prompts(id,title,content,updated_at) VALUES('p2','t','c','now')",[])?;
            tx.send(state.prompts().unwrap().as_array().unwrap().len()).unwrap();
            t.commit()
        }).unwrap();
        assert_eq!(rx.recv().unwrap(),1);
        drop(state);let _=std::fs::remove_file(path);
    }
}
