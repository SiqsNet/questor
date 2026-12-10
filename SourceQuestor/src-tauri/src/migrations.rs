//! Numerowane migracje schematu SQLite. `PRAGMA user_version` to numer ostatniej wykonanej migracji.
//!
//! Zasady:
//! - Migracja 3 („baseline”) to dotychczasowy, idempotentny schemat 0.5.1 (`CREATE … IF NOT EXISTS` i `install*` modułów).
//!   Bazy sprzed wersjonowania mają `user_version` 0 albo 2, więc baseline wykona się na nich dokładnie raz.
//! - Każda kolejna migracja ma kolejny numer, działa w jednej transakcji `IMMEDIATE` i sama nie może otwierać
//!   transakcji. Ustawienie `user_version` jest częścią tej transakcji, więc przerwana migracja nie zostawia
//!   bazy w stanie „pół na pół”.
//! - Baza z nowszej aplikacji (`user_version` > `CURRENT`) otwiera się bez migracji, z ostrzeżeniem w logu,
//!   bo zmiany schematu są addytywne.
//!
//! Jak dodać migrację: dopisz `Migration { version: CURRENT + 1, … }` na koniec `list()`, podnieś `CURRENT`,
//! a w funkcji użyj `ALTER TABLE … ADD COLUMN`, `CREATE TABLE`, `INSERT … SELECT`. Zmianę ograniczenia (CHECK)
//! rób wzorcem rename-copy-drop (jak `install_provider_schema`).
use rusqlite::Connection;

pub const CURRENT: i64 = 26;

pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub apply: fn(&Connection) -> rusqlite::Result<()>,
}

#[derive(Default, Debug)]
pub struct Outcome {
    pub from: i64,
    pub applied: Vec<&'static str>,
    pub newer_than_app: bool,
}

pub fn list() -> Vec<Migration> {
    vec![
        Migration { version: 3, name: "baseline-0.5.1", apply: baseline },
        Migration { version: 4, name: "claude-code", apply: claude_code },
        Migration { version: 5, name: "debate", apply: debate },
        Migration { version: 6, name: "knowledge-usage", apply: knowledge_usage },
        Migration { version: 7, name: "conversation-folders", apply: conversation_folders },
        Migration { version: 8, name: "pseudonyms", apply: crate::pseudonyms::install },
        Migration { version: 9, name: "debate-lessons", apply: debate_lessons },
        Migration { version: 10, name: "codex-agent", apply: codex_agent },
        Migration { version: 11, name: "plugins", apply: crate::plugins::install },
        Migration { version: 12, name: "autonomy", apply: autonomy },
        Migration { version: 13, name: "native-history", apply: native_history },
        Migration { version: 14, name: "job-automation", apply: crate::jobs::install_automation },
        Migration { version: 15, name: "skills", apply: crate::skills::install },
        Migration { version: 16, name: "memory", apply: crate::memory::install },
        Migration { version: 17, name: "project-notes-to-memory", apply: crate::memory::migrate_project_notes },
        Migration { version: 18, name: "team-mode-removed", apply: team_removed },
        Migration { version: 19, name: "credential-vault", apply: crate::vault::install },
        Migration { version: 20, name: "task-state", apply: crate::task_state::install },
        Migration { version: 21, name: "process-watch", apply: crate::process_watch::install },
        Migration { version: 22, name: "stage-plans", apply: crate::stage_plan::install },
        Migration { version: 23, name: "openai-pricing", apply: crate::pricing::install },
        Migration { version: 24, name: "luna-pricing", apply: crate::pricing::install_luna },
        Migration { version: 25, name: "task-objectives", apply: crate::task_contract::install },
        Migration { version: 26, name: "library-metadata", apply: crate::library_metadata::install },
    ]
}

pub fn version(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("PRAGMA user_version", [], |r| r.get(0))
}

/// Wykonuje brakujące migracje. Bezpieczne przy równoległym otwarciu z `--configure-token-stdin`
/// (baseline jest idempotentny, a kolejne migracje blokują bazę na czas transakcji).
pub fn apply(db: &Connection) -> Result<Outcome, String> {
    let from = version(db).map_err(|e| format!("SQLite: {e}"))?;
    let mut outcome = Outcome { from, ..Default::default() };
    if from > CURRENT { outcome.newer_than_app = true; return Ok(outcome); }
    for migration in list().into_iter().filter(|m| m.version > from) {
        let result = if migration.version == 3 {
            // Baseline woła installery, które same otwierają transakcje, więc nie opakowujemy go kolejną.
            (migration.apply)(db).and_then(|_| db.pragma_update(None, "user_version", migration.version))
        } else {
            let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)
                .map_err(|e| format!("Migracja {} ({}): {e}", migration.version, migration.name))?;
            (migration.apply)(&tx)
                .and_then(|_| tx.pragma_update(None, "user_version", migration.version))
                .and_then(|_| tx.commit())
        };
        result.map_err(|e| format!("Migracja {} ({}) nie powiodła się: {e}", migration.version, migration.name))?;
        outcome.applied.push(migration.name);
    }
    Ok(outcome)
}

/// Migracja 18: usunięcie trybu zespołowego. `conversation_team` (przełączniki per rozmowa) znika zawsze, a `team_runs` (zapisane opinie ról) tylko wtedy,
/// gdy jest pusta, żeby nie kasować historii analiz użytkownika. Niepusta tabela zostaje bez użycia i można ją usunąć ręcznie (`DROP TABLE team_runs`).
fn team_removed(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("DROP TABLE IF EXISTS conversation_team;")?;
    let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='team_runs')", [], |r| r.get(0))?;
    if exists {
        let rows: i64 = db.query_row("SELECT COUNT(*) FROM team_runs", [], |r| r.get(0))?;
        if rows == 0 { db.execute_batch("DROP TABLE team_runs;")?; }
    }
    Ok(())
}

fn has_column(db: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name=?1)"), [column], |r| r.get(0))
}

/// Tryb autonomiczny: znacznik zadań do wznowienia po restarcie (`runtime_tasks.resume_from` = ostatnia aktywność sprzed restartu).
fn autonomy(db: &Connection) -> rusqlite::Result<()> {
    if !has_column(db, "runtime_tasks", "resume_from")? { db.execute_batch("ALTER TABLE runtime_tasks ADD COLUMN resume_from TEXT;")?; }
    // Zwinięcia kontekstu: streszczenia modelu zastępujące w transkrypcie zakres wiadomości (dane w `messages` zostają).
    db.execute_batch("CREATE TABLE IF NOT EXISTS context_folds(
        id INTEGER PRIMARY KEY AUTOINCREMENT, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        first_rowid INTEGER NOT NULL, through_rowid INTEGER NOT NULL, summary TEXT NOT NULL, method TEXT NOT NULL DEFAULT 'llm-v1', created_at TEXT NOT NULL,
        UNIQUE(conversation_id, first_rowid, through_rowid));
        CREATE INDEX IF NOT EXISTS context_folds_conversation ON context_folds(conversation_id, first_rowid);")?;
    // Autonauka: szkice wniosków z zadań czekające na decyzję użytkownika (tryb `suggest`) oraz ślad zapisanych/odrzuconych.
    db.execute_batch("CREATE TABLE IF NOT EXISTS task_lessons(
        task_id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, lessons_json TEXT NOT NULL,
        status TEXT NOT NULL CHECK(status IN ('draft','saved','dismissed')), created_at TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS task_lessons_conversation ON task_lessons(conversation_id, status);")?;
    Ok(())
}

/// Natywna historia narzędzi: identyfikator wywołania zwrócony przez model i grupa odpowiedzi (wsad wywołań) na karcie narzędzia.
fn native_history(db: &Connection) -> rusqlite::Result<()> {
    for column in ["call_id", "call_group"] {
        if !has_column(db, "tool_runs", column)? { db.execute_batch(&format!("ALTER TABLE tool_runs ADD COLUMN {column} TEXT;"))?; }
    }
    db.execute_batch("CREATE INDEX IF NOT EXISTS tool_runs_call_group ON tool_runs(call_group);")
}

/// Integracja z Claude Code: dostawca `claude_code`, sesja do `--resume`, rodzaj karty w `tool_runs`, podzadania `delegate`.
fn claude_code(db: &Connection) -> rusqlite::Result<()> {
    let provider_sql: String = db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='conversation_provider'", [], |r| r.get(0))?;
    if !provider_sql.contains("'claude_code'") {
        db.execute_batch("ALTER TABLE conversation_provider RENAME TO conversation_provider_v3;
            CREATE TABLE conversation_provider(conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE, provider TEXT NOT NULL CHECK(provider IN ('claude','openrouter','openai','claude_code')));
            INSERT INTO conversation_provider SELECT conversation_id,provider FROM conversation_provider_v3;
            DROP TABLE conversation_provider_v3;")?;
    }
    if !has_column(db, "conversations", "claude_session_id")? { db.execute_batch("ALTER TABLE conversations ADD COLUMN claude_session_id TEXT;")?; }
    if !has_column(db, "tool_runs", "kind")? {
        db.execute_batch("ALTER TABLE tool_runs ADD COLUMN kind TEXT NOT NULL DEFAULT 'powershell';
            UPDATE tool_runs SET kind=CASE WHEN diagnostic=1 THEN 'diagnostics' WHEN browser_grant IS NOT NULL THEN 'browser' WHEN ssh_grant IS NOT NULL THEN 'ssh' ELSE 'powershell' END;")?;
    }
    if !has_column(db, "tool_runs", "external_id")? { db.execute_batch("ALTER TABLE tool_runs ADD COLUMN external_id TEXT; CREATE INDEX IF NOT EXISTS tool_runs_external ON tool_runs(external_id);")?; }
    if !has_column(db, "runtime_tasks", "agent")? { db.execute_batch("ALTER TABLE runtime_tasks ADD COLUMN agent TEXT NOT NULL DEFAULT '';")?; }
    if !has_column(db, "runtime_tasks", "cost_usd")? { db.execute_batch("ALTER TABLE runtime_tasks ADD COLUMN cost_usd REAL;")?; }
    Ok(())
}

/// Debata dostawców AI: przebiegi, wypowiedzi (rundy) i ustawienia per rozmowa.
fn debate(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("
      CREATE TABLE IF NOT EXISTS debates(id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        source_message_id TEXT, task_id TEXT, settings_json TEXT NOT NULL, status TEXT NOT NULL, rounds INTEGER NOT NULL DEFAULT 0,
        cost_usd REAL, result TEXT, result_message_id TEXT, error TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS debates_conversation ON debates(conversation_id, created_at);
      CREATE TABLE IF NOT EXISTS debate_turns(id TEXT PRIMARY KEY, debate_id TEXT NOT NULL REFERENCES debates(id) ON DELETE CASCADE,
        round INTEGER NOT NULL, speaker TEXT NOT NULL, provider TEXT NOT NULL, model TEXT, decision TEXT, version TEXT, accepted_version TEXT,
        payload TEXT NOT NULL DEFAULT '', error TEXT, read_tool_run_id TEXT, cost_usd REAL, created_at TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS debate_turns_debate ON debate_turns(debate_id, round);
      CREATE TABLE IF NOT EXISTS conversation_debate(conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE, settings_json TEXT NOT NULL);")
}

/// Skille i referencje: flaga „zawsze dołączaj” i dziennik użycia materiałów w turach (okno „Materiały”).
fn knowledge_usage(db: &Connection) -> rusqlite::Result<()> {
    if !has_column(db, "knowledge_documents", "always")? { db.execute_batch("ALTER TABLE knowledge_documents ADD COLUMN always INTEGER NOT NULL DEFAULT 0;")?; }
    db.execute_batch("CREATE TABLE IF NOT EXISTS knowledge_usage(id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        path TEXT NOT NULL, query TEXT NOT NULL, sources_json TEXT NOT NULL, chars INTEGER NOT NULL, truncated INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS knowledge_usage_conversation ON knowledge_usage(conversation_id, created_at);")
}

/// Foldery rozmów i ręczna kolejność w panelu (`folders.rs`). Kolejność startowa = dotychczasowa (najnowsze na górze).
fn conversation_folders(db: &Connection) -> rusqlite::Result<()> {
    crate::folders::install(db)?;
    if !has_column(db, "conversations", "folder_id")? { db.execute_batch("ALTER TABLE conversations ADD COLUMN folder_id TEXT REFERENCES conversation_folders(id) ON DELETE SET NULL;")?; }
    if !has_column(db, "conversations", "sort_order")? {
        db.execute_batch("ALTER TABLE conversations ADD COLUMN sort_order REAL NOT NULL DEFAULT 0;
          UPDATE conversations SET sort_order=(SELECT count(*) FROM conversations c2 WHERE c2.updated_at>conversations.updated_at OR (c2.updated_at=conversations.updated_at AND c2.id<conversations.id));")?;
    }
    db.execute_batch("CREATE INDEX IF NOT EXISTS conversations_folder ON conversations(folder_id);")
}

/// Wnioski z debat w bibliotece: status (`unconfirmed`/`confirmed`, puste dla zwykłych materiałów) i zakres (folder roboczy, puste = wszędzie).
fn debate_lessons(db: &Connection) -> rusqlite::Result<()> {
    if !has_column(db, "knowledge_documents", "status")? { db.execute_batch("ALTER TABLE knowledge_documents ADD COLUMN status TEXT NOT NULL DEFAULT '';")?; }
    if !has_column(db, "knowledge_documents", "scope")? { db.execute_batch("ALTER TABLE knowledge_documents ADD COLUMN scope TEXT NOT NULL DEFAULT '';")?; }
    Ok(())
}

/// Schemat 0.5.1 w postaci idempotentnej. Nowych tabel nie dopisuj tutaj, tylko jako kolejną migrację.
fn baseline(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("
      CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS secrets(key TEXT PRIMARY KEY,value BLOB NOT NULL);
      CREATE TABLE IF NOT EXISTS conversations(id TEXT PRIMARY KEY,title TEXT NOT NULL,created_at TEXT NOT NULL,updated_at TEXT NOT NULL,pinned INTEGER NOT NULL DEFAULT 0,archived INTEGER NOT NULL DEFAULT 0,working_directory TEXT NOT NULL DEFAULT '',mode TEXT NOT NULL DEFAULT 'chat');
      CREATE TABLE IF NOT EXISTS messages(id TEXT PRIMARY KEY,conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,role TEXT NOT NULL,content TEXT NOT NULL,status TEXT NOT NULL,created_at TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS messages_conversation ON messages(conversation_id,created_at);
      CREATE TABLE IF NOT EXISTS prompts(id TEXT PRIMARY KEY,title TEXT NOT NULL,content TEXT NOT NULL,updated_at TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS tool_runs(id TEXT PRIMARY KEY,message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,explanation TEXT NOT NULL,script TEXT NOT NULL,working_directory TEXT NOT NULL,status TEXT NOT NULL,stdout TEXT NOT NULL DEFAULT '',stderr TEXT NOT NULL DEFAULT '',exit_code INTEGER,step INTEGER NOT NULL,created_at TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS technical_logs(id INTEGER PRIMARY KEY AUTOINCREMENT,timestamp_utc TEXT NOT NULL,run_id TEXT NOT NULL,level TEXT NOT NULL,category TEXT NOT NULL,action TEXT NOT NULL,status TEXT NOT NULL,conversation_id TEXT,message TEXT NOT NULL,details_json TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS logs_time ON technical_logs(timestamp_utc,id);
      CREATE INDEX IF NOT EXISTS logs_conversation ON technical_logs(conversation_id,id);
      CREATE INDEX IF NOT EXISTS logs_filter ON technical_logs(level,status,id);")?;
    db.execute_batch(crate::images::SCHEMA)?;
    crate::usage::install_schema(db)?;
    crate::knowledge::install_schema(db)?;
    crate::config::install_schema(db)?;
    crate::jobs::install_schema(db)?;
    crate::mcp_client::install(db)?;
    crate::store::install_provider_schema(db)?;
    crate::project_memory::install(db)?;
    crate::ssh_profiles::install(db)?;
    crate::context_budget::install_schema(db)?;
    crate::task_events::install(db)?;
    crate::task_runtime::install(db)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{id, AppState};

    fn temp(name: &str) -> std::path::PathBuf { std::env::temp_dir().join(format!("cpt-migrations-{name}-{}.sqlite3", id())) }

    #[test]
    fn migration_adds_kind_and_claude_code_provider() {
        let path = temp("claude-code");
        let state = AppState::open(&path).unwrap();
        let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
        let message = state.append(&conv, "assistant", "x", "success").unwrap();
        // Wiersze zapisane jak przed migracją 4 (bez kolumny kind w INSERT).
        state.with_db(|db| {
            db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,diagnostic) VALUES('d',?1,?2,'e','s','','success',1,'t',1)", rusqlite::params![message, conv])?;
            db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,ssh_grant) VALUES('h',?1,?2,'e','s','','success',1,'t','g')", rusqlite::params![message, conv])?;
            db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,browser_grant) VALUES('b',?1,?2,'e','s','','success',1,'t','g')", rusqlite::params![message, conv])?;
            db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at) VALUES('p',?1,?2,'e','s','','success',1,'t')", rusqlite::params![message, conv])?;
            db.pragma_update(None, "user_version", 3)
        }).unwrap();
        // Symulacja bazy sprzed migracji 4: usuń kolumnę kind, jeśli istnieje (świeża baza ma już CURRENT).
        state.with_db(|db| { let has: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('tool_runs') WHERE name='kind')", [], |r| r.get(0))?; if has { db.execute_batch("DROP INDEX IF EXISTS tool_runs_external; ALTER TABLE tool_runs DROP COLUMN kind; ALTER TABLE tool_runs DROP COLUMN external_id;")?; } Ok(()) }).unwrap();
        state.with_db(|db| { let has: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('conversations') WHERE name='claude_session_id')", [], |r| r.get(0))?; if has { db.execute_batch("ALTER TABLE conversations DROP COLUMN claude_session_id;")?; } Ok(()) }).unwrap();
        drop(state);
        let state = AppState::open(&path).unwrap();
        assert_eq!(state.with_db(version).unwrap(), CURRENT);
        let kind = |id: &str| state.with_db(|db| db.query_row("SELECT kind FROM tool_runs WHERE id=?1", [id], |r| r.get::<_, String>(0))).unwrap();
        assert_eq!((kind("d").as_str(), kind("h").as_str(), kind("b").as_str(), kind("p").as_str()), ("diagnostics", "ssh", "browser", "powershell"));
        state.with_db(|db| db.execute("INSERT OR REPLACE INTO conversation_provider(conversation_id,provider) VALUES(?1,'claude_code')", [&conv])).unwrap();
        assert!(state.with_db(|db| db.execute("INSERT OR REPLACE INTO conversation_provider(conversation_id,provider) VALUES(?1,'inny')", [&conv])).is_err());
        for (table, column) in [("conversations", "claude_session_id"), ("tool_runs", "external_id"), ("runtime_tasks", "agent"), ("runtime_tasks", "cost_usd")] {
            assert!(state.with_db(|db| db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name='{column}')"), [], |r| r.get::<_, bool>(0))).unwrap(), "{table}.{column}");
        }
        drop(state);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn migration_5_creates_debate_tables() {
        let path = temp("debate");
        let state = AppState::open(&path).unwrap();
        state.with_db(|db| db.execute_batch("DROP TABLE IF EXISTS debate_turns; DROP TABLE IF EXISTS debates; DROP TABLE IF EXISTS conversation_debate; PRAGMA user_version=4;")).unwrap();
        drop(state);
        let state = AppState::open(&path).unwrap();
        assert!(state.with_db(version).unwrap() >= 5);
        for (table, column) in [("debates", "result_message_id"), ("debates", "settings_json"), ("debate_turns", "read_tool_run_id"), ("debate_turns", "accepted_version"), ("conversation_debate", "settings_json")] {
            assert!(state.with_db(|db| db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name='{column}')"), [], |r| r.get::<_, bool>(0))).unwrap(), "{table}.{column}");
        }
        drop(state);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn migration_6_adds_knowledge_usage_and_always() {
        let path = temp("knowledge");
        let state = AppState::open(&path).unwrap();
        state.with_db(|db| db.execute_batch("DROP TABLE IF EXISTS knowledge_usage; ALTER TABLE knowledge_documents DROP COLUMN always; PRAGMA user_version=5;")).unwrap();
        drop(state);
        let state = AppState::open(&path).unwrap();
        assert_eq!(state.with_db(version).unwrap(), CURRENT);
        for (table, column) in [("knowledge_documents", "always"), ("knowledge_usage", "sources_json"), ("knowledge_usage", "path")] {
            assert!(state.with_db(|db| db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('{table}') WHERE name='{column}')"), [], |r| r.get::<_, bool>(0))).unwrap(), "{table}.{column}");
        }
        drop(state);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn migration_12_adds_resume_marker_to_runtime_tasks() {
        let path = temp("autonomy-12");
        let state = AppState::open(&path).unwrap();
        state.with_db(|db| db.execute_batch("ALTER TABLE runtime_tasks DROP COLUMN resume_from; DROP TABLE context_folds; DROP TABLE task_lessons; PRAGMA user_version=11;")).unwrap();
        drop(state);
        let state = AppState::open(&path).unwrap();
        assert_eq!(state.with_db(version).unwrap(), CURRENT);
        assert!(state.with_db(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('runtime_tasks') WHERE name='resume_from')", [], |r| r.get::<_, bool>(0))).unwrap());
        for column in ["task_id", "conversation_id", "lessons_json", "status"] {
            assert!(state.with_db(|db| db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('task_lessons') WHERE name='{column}')"), [], |r| r.get::<_, bool>(0))).unwrap(), "task_lessons.{column}");
        }
        for column in ["first_rowid", "through_rowid", "summary"] {
            assert!(state.with_db(|db| db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('context_folds') WHERE name='{column}')"), [], |r| r.get::<_, bool>(0))).unwrap(), "context_folds.{column}");
        }
        drop(state);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn migration_13_adds_call_columns_to_tool_runs() {
        let path = temp("native-13");
        let state = AppState::open(&path).unwrap();
        state.with_db(|db| db.execute_batch("DROP INDEX IF EXISTS tool_runs_call_group; ALTER TABLE tool_runs DROP COLUMN call_group; ALTER TABLE tool_runs DROP COLUMN call_id; PRAGMA user_version=12;")).unwrap();
        drop(state);
        let state = AppState::open(&path).unwrap();
        assert_eq!(state.with_db(version).unwrap(), CURRENT);
        for column in ["call_id", "call_group"] {
            assert!(state.with_db(|db| db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('tool_runs') WHERE name='{column}')"), [], |r| r.get::<_, bool>(0))).unwrap(), "tool_runs.{column}");
        }
        drop(state);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn migration_11_creates_plugins_table() {
        let path = temp("plugins");
        let state = AppState::open(&path).unwrap();
        state.with_db(|db| db.execute_batch("DROP TABLE IF EXISTS plugins; PRAGMA user_version=10;")).unwrap();
        drop(state);
        let state = AppState::open(&path).unwrap();
        assert_eq!(state.with_db(version).unwrap(), CURRENT);
        for column in ["payload", "enabled"] {
            assert!(state.with_db(|db| db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM pragma_table_info('plugins') WHERE name='{column}')"), [], |r| r.get::<_, bool>(0))).unwrap(), "plugins.{column}");
        }
        drop(state);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn legacy_database_gets_baseline_once_and_keeps_data() {
        let path = temp("legacy");
        {
            // Baza sprzed wersjonowania: tylko rdzeń, user_version=2 ustawiane bezwarunkowo.
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
                CREATE TABLE conversations(id TEXT PRIMARY KEY,title TEXT NOT NULL,created_at TEXT NOT NULL,updated_at TEXT NOT NULL,pinned INTEGER NOT NULL DEFAULT 0,archived INTEGER NOT NULL DEFAULT 0,working_directory TEXT NOT NULL DEFAULT '',mode TEXT NOT NULL DEFAULT 'chat');
                INSERT INTO conversations VALUES('c1','Stara rozmowa','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z',0,0,'','chat');
                INSERT INTO conversations VALUES('c2','Nowsza rozmowa','2026-01-02T00:00:00Z','2026-01-02T00:00:00Z',0,0,'','chat');
                PRAGMA user_version=2;").unwrap();
        }
        let state = AppState::open(&path).unwrap();
        assert_eq!(state.with_db(version).unwrap(), CURRENT);
        // Migracja 7 zachowuje dotychczasową kolejność: najnowsza rozmowa na górze, bez folderu.
        let rows = state.conversations("", false).unwrap();
        assert_eq!((rows[0]["title"].as_str(), rows[1]["title"].as_str()), (Some("Nowsza rozmowa"), Some("Stara rozmowa")));
        assert!(rows[0]["folder_id"].is_null());
        assert!(state.with_db(|db| db.query_row("SELECT count(*) FROM ssh_profiles", [], |r| r.get::<_, i64>(0))).is_ok());
        assert_eq!(state.with_db(|db| db.query_row("SELECT count(*) FROM technical_logs WHERE action='migration'", [], |r| r.get::<_, i64>(0))).unwrap(), 1);
        drop(state);
        let state = AppState::open(&path).unwrap();
        assert_eq!(state.with_db(|db| db.query_row("SELECT count(*) FROM technical_logs WHERE action='migration'", [], |r| r.get::<_, i64>(0))).unwrap(), 1, "baseline nie może wykonać się drugi raz");
        drop(state);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn newer_database_opens_with_a_warning_and_versions_are_sequential() {
        let versions: Vec<i64> = list().iter().map(|m| m.version).collect();
        assert_eq!(versions.last().copied(), Some(CURRENT));
        assert!(versions.windows(2).all(|w| w[1] == w[0] + 1));
        let path = temp("newer");
        let state = AppState::open(&path).unwrap();
        state.with_db(|db| db.pragma_update(None, "user_version", CURRENT + 10)).unwrap();
        drop(state);
        let state = AppState::open(&path).unwrap();
        assert_eq!(state.with_db(version).unwrap(), CURRENT + 10);
        assert_eq!(state.with_db(|db| db.query_row("SELECT count(*) FROM technical_logs WHERE action='migration' AND level='warning'", [], |r| r.get::<_, i64>(0))).unwrap(), 1);
        drop(state);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn migration_18_drops_team_tables_but_keeps_saved_team_opinions() {
        let team_schema = "CREATE TABLE team_runs(id TEXT PRIMARY KEY,group_id TEXT NOT NULL,conversation_id TEXT NOT NULL,round INTEGER NOT NULL,role TEXT NOT NULL,status TEXT NOT NULL,created_at TEXT NOT NULL);\
            CREATE TABLE conversation_team(conversation_id TEXT PRIMARY KEY,enabled INTEGER NOT NULL,rounds INTEGER NOT NULL,concurrency INTEGER NOT NULL);\
            INSERT INTO conversation_team VALUES('c1',1,2,2);";
        let table_exists = |state: &crate::store::AppState, name: &str| state.with_db(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)", [name], |r| r.get::<_, bool>(0))).unwrap();
        for (label, rows, keeps) in [("empty", false, false), ("with-opinions", true, true)] {
            let path = std::env::temp_dir().join(format!("cpt-mig18-{label}-{}.sqlite3", crate::store::id()));
            let state = crate::store::AppState::open(&path).unwrap();
            assert!(!table_exists(&state, "team_runs") && !table_exists(&state, "conversation_team"), "świeża baza nie tworzy już tabel zespołu");
            state.with_db(|db| db.execute_batch(team_schema)).unwrap();
            if rows { state.with_db(|db| db.execute("INSERT INTO team_runs VALUES('r1','g','c1',1,'Analityk','success','2026-11-10T10:00:00.000Z')", [])).unwrap(); }
            state.with_db(|db| db.execute_batch("PRAGMA user_version=17;")).unwrap();
            drop(state);
            let state = crate::store::AppState::open(&path).unwrap();
            assert_eq!(state.with_db(version).unwrap(), CURRENT);
            assert!(!table_exists(&state, "conversation_team"), "{label}: przełączniki per rozmowa znikają zawsze");
            assert_eq!(table_exists(&state, "team_runs"), keeps, "{label}: team_runs znika tylko, gdy jest pusta");
            drop(state);
            let _ = std::fs::remove_file(path);
        }
    }
}

fn codex_agent(db: &Connection) -> rusqlite::Result<()> {
    let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE name='conversation_provider'",[],|r|r.get(0))?;
    if !sql.contains("'codex'") {
    db.execute_batch("ALTER TABLE conversation_provider RENAME TO conversation_provider_v9;
        CREATE TABLE conversation_provider(conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE, provider TEXT NOT NULL CHECK(provider IN ('claude','openrouter','openai','claude_code','codex')));
        INSERT INTO conversation_provider SELECT * FROM conversation_provider_v9;
        DROP TABLE conversation_provider_v9;")?;
    }
    if !has_column(db,"conversations","codex_thread_id")? {db.execute_batch("ALTER TABLE conversations ADD COLUMN codex_thread_id TEXT;")?;}
    Ok(())
}
