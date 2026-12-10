//! Import i eksport konfiguracji jako pakiet JSON, wspólny dla GUI, mostu MCP i CLI `--api`.
//! Sekrety (tokeny, hasła SSH, Bearer MCP) nigdy nie opuszczają DPAPI: pakiet ich nie zawiera,
//! a raport importu wskazuje, gdzie trzeba je wpisać ponownie.
use crate::{core, jobs, mcp_client, openrouter::{self, Provider}, project_memory, ssh_profiles,
    store::{id, now, redact, AppState}};
use rusqlite::params;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};

pub const FORMAT: &str = "Quaestor.config";
pub const VERSION: u64 = 1;
pub static SECTIONS: [&str; 11] = ["settings", "autonomy", "providers", "ssh_profiles", "mcp_servers", "prompts", "jobs", "documents", "project_memory", "memory", "plugins"];
const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ITEMS: usize = 2000;
const DOCUMENT_CHARS: usize = 512 * 1024;

/// Skąd przyszło żądanie. Most MCP/CLI nie może włączyć wykonywania PowerShell bez zatwierdzania.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Origin { Gui, Bridge }

impl Origin {
    fn key(self) -> &'static str { match self { Self::Gui => "gui", Self::Bridge => "api" } }
}

/// Rozwija nazwy sekcji: puste lub `all` = wszystkie, `profiles` = profile SSH i serwery MCP.
pub fn sections(requested: Option<Vec<String>>) -> Result<Vec<&'static str>, String> {
    let requested = requested.unwrap_or_default();
    if requested.is_empty() || requested.iter().any(|name| name == "all") { return Ok(SECTIONS.to_vec()); }
    let mut out: Vec<&'static str> = Vec::new();
    for name in &requested {
        let expanded: Vec<&'static str> = if name == "profiles" {
            vec!["ssh_profiles", "mcp_servers"]
        } else {
            vec![*SECTIONS.iter().find(|section| **section == name.as_str())
                .ok_or_else(|| format!("Nieznana sekcja: {name}. Dostępne: all, profiles, {}.", SECTIONS.join(", ")))?]
        };
        for section in expanded { if !out.contains(&section) { out.push(section); } }
    }
    Ok(out)
}

// ---------------------------------------------------------------- eksport

pub fn export(state: &AppState, sections: &[&str]) -> Result<Value, String> {
    let mut bundle = json!({"format":FORMAT,"version":VERSION,"app_version":env!("CARGO_PKG_VERSION"),
        "exported_at":now(),"sections":sections,"secrets_included":false});
    for section in sections {
        bundle[*section] = match *section {
            "settings" => {
                let s = state.settings()?;
                json!({"proxy_url":s.proxy_url,"theme":s.theme,"shell":s.shell,"timeout_seconds":s.timeout_seconds,
                    "retention_days":s.retention_days,
                    "default_working_directory":s.default_working_directory,
                    "color_theme":s.color_theme,"language":s.language,
                    "proxy_enabled":state.proxy_enabled()?,"auto_approve_powershell":state.auto_approve_powershell()?})
            }
            "autonomy" => serde_json::to_value(crate::autonomy::settings(state)?).map_err(|e| e.to_string())?,
            "providers" => json!({
                "openrouter":{"model":openrouter::config(state, Provider::OpenRouter)?["model"]},
                "openai":{"model":openrouter::config(state, Provider::OpenAi)?["model"]},
                "fallback":openrouter::fallback_settings(state)?,
            }),
            "ssh_profiles" => Value::Array(ssh_profiles::list(state)?.into_iter().map(|p| json!({
                "name":p.name,"group":p.group,"target":p.target,"password":p.password,
                "username":p.username,"port":p.port,"host_key":p.host_key,
            })).collect()),
            "mcp_servers" => Value::Array(mcp_client::list(state)?.into_iter().map(|server| {
                // Argumenty STDIO leżą w bazie jawnie; do pliku trafiają po maskowaniu sekretów.
                let args: Vec<String> = server.args.iter().map(|arg| redact(arg)).collect();
                let redacted = args != server.args;
                json!({"name":server.name,"transport":server.transport,"target":server.target,"args":args,
                    "args_redacted":redacted,"token_required":server.token_present})
            }).collect()),
            "prompts" => Value::Array(state.prompts()?.as_array().cloned().unwrap_or_default().into_iter()
                .map(|p| json!({"title":p["title"],"content":p["content"]})).collect()),
            "jobs" => Value::Array(jobs::list(state)?.as_array().cloned().unwrap_or_default().into_iter()
                .map(|j| json!({"title":j["title"],"prompt":j["prompt"],"scheduled_at":j["scheduled_at"],
                    "recurrence":j["recurrence"],"cron_expr":j["cron_expr"],"enabled":j["enabled"]})).collect()),
            "documents" => state.with_db(|db| {
                let mut stmt = db.prepare("SELECT title,kind,source_path,content,enabled,always,status,scope FROM knowledge_documents ORDER BY kind DESC,title COLLATE NOCASE")?;
                let rows = stmt.query_map([], |r| Ok(json!({"title":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,
                    "source_path":r.get::<_,String>(2)?,"content":r.get::<_,String>(3)?,"enabled":r.get::<_,bool>(4)?,
                    "always":r.get::<_,bool>(5)?,"status":r.get::<_,String>(6)?,"scope":r.get::<_,String>(7)?})))?;
                Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
            })?,
            "plugins" => Value::Array(crate::plugins::list(state)?.into_iter().map(|p| { let mut v = p.payload; v["enabled"] = json!(p.enabled); v }).collect()),
            "project_memory" => state.with_db(|db| {
                let mut stmt = db.prepare("SELECT folder,kind,title,content FROM project_memory ORDER BY folder,kind,title")?;
                let rows = stmt.query_map([], |r| Ok(json!({"folder":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,
                    "title":r.get::<_,String>(2)?,"content":r.get::<_,String>(3)?})))?;
                Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
            })?,
            "memory" => crate::memory::export(state)?,
            other => return Err(format!("Nieznana sekcja: {other}")),
        };
    }
    Ok(bundle)
}

/// Liczba elementów w każdej sekcji pakietu (do komunikatów i podglądu).
pub fn summary(bundle: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for section in SECTIONS {
        match bundle.get(section) {
            Some(Value::Array(rows)) => { out.insert(section.into(), json!(rows.len())); }
            Some(Value::Object(_)) => { out.insert(section.into(), json!(1)); }
            _ => {}
        }
    }
    Value::Object(out)
}

pub fn default_file_name() -> String {
    format!("quaestor-konfiguracja-{}.json", chrono::Local::now().format("%Y-%m-%d"))
}

pub fn read_file(path: &str) -> Result<Value, String> {
    let path = Path::new(path.trim());
    if !path.is_absolute() { return Err("Podaj pełną ścieżkę do pliku pakietu JSON.".into()); }
    let meta = std::fs::metadata(path).map_err(|_| "Nie można odczytać pliku pakietu.".to_string())?;
    if !meta.is_file() { return Err("Wskazana ścieżka nie jest plikiem.".into()); }
    if meta.len() > MAX_BUNDLE_BYTES { return Err("Plik pakietu jest większy niż 32 MB.".into()); }
    let bytes = std::fs::read(path).map_err(|e| format!("Nie można odczytać pliku pakietu. {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| "Plik pakietu musi być zapisany w UTF-8.".to_string())?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("Nieprawidłowy JSON pakietu: {e}"))
}

pub fn write_file(path: &str, bundle: &Value, overwrite: bool) -> Result<String, String> {
    let path = Path::new(path.trim());
    if !path.is_absolute() { return Err("Podaj pełną ścieżkę pliku docelowego.".into()); }
    if !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
        return Err("Plik pakietu musi mieć rozszerzenie .json.".into());
    }
    if !path.parent().is_some_and(Path::is_dir) { return Err("Folder docelowy nie istnieje.".into()); }
    if path.exists() && !overwrite { return Err("Plik już istnieje. Podaj overwrite=true, aby go nadpisać.".into()); }
    let text = serde_json::to_string_pretty(bundle).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("Nie udało się zapisać pliku pakietu. {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

// ---------------------------------------------------------------- ustawienia (wspólne z narzędziem update_settings)

/// Zmiana wybranych ustawień. Pola pominięte zostają bez zmian.
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct SettingsPatch {
    /// Wybór motywu kolorów i języka: stosowany po imporcie sekcji `plugins` (w `import`), nie w `apply_settings`.
    pub color_theme: Option<String>,
    pub language: Option<String>,
    pub proxy_url: Option<String>,
    pub theme: Option<String>,
    pub shell: Option<String>,
    pub timeout_seconds: Option<u64>,
    pub retention_days: Option<u64>,
    pub default_working_directory: Option<String>,
    pub proxy_enabled: Option<bool>,
    pub auto_approve_powershell: Option<bool>,
}

/// Zwraca ostrzeżenia (np. pominięty folder, usunięty token). Błąd walidacji przerywa całą zmianę.
pub fn apply_settings(state: &AppState, patch: SettingsPatch, origin: Origin, dry_run: bool) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    let _settings = crate::store::settings_guard();
    let mut s = state.settings()?;
    let old = s.clone();
    if let Some(t) = patch.theme { if !["light","dark","system"].contains(&t.as_str()) { return Err("Nieznany motyw".into()); } s.theme = t; }
    if let Some(u) = patch.proxy_url { s.proxy_url = core::validate_url(&u)?; }
    if let Some(sh) = patch.shell { if !["auto","pwsh","powershell"].contains(&sh.as_str()) { return Err("Nieznany wariant PowerShell".into()); } s.shell = sh; }
    if let Some(t) = patch.timeout_seconds { if !(5..=300).contains(&t) { return Err("Limit czasu musi wynosić 5–300 s".into()); } s.timeout_seconds = t; }
    if let Some(d) = patch.retention_days { if !(1..=365).contains(&d) { return Err("Retencja musi wynosić 1–365 dni".into()); } s.retention_days = d; }
    if let Some(folder) = patch.default_working_directory {
        if folder.trim().is_empty() { s.default_working_directory = String::new(); }
        else {
            match core::normalize_directory(&folder) {
                Ok(normalized) => s.default_working_directory = normalized,
                Err(_) => warnings.push("Pominięto domyślny folder roboczy: nie istnieje na tym komputerze.".into()),
            }
        }
    }
    let url_changed = old.proxy_url != s.proxy_url;
    if url_changed && old.token_present { warnings.push("Zmieniono adres proxy, więc zapisany token zostanie usunięty. Wpisz token ponownie w Ustawieniach.".into()); }
    let enable_auto = patch.auto_approve_powershell == Some(true) && !state.auto_approve_powershell()?;
    if enable_auto && origin == Origin::Bridge {
        warnings.push("Pominięto auto_approve_powershell: wykonywanie PowerShell bez zatwierdzania włączysz tylko w GUI.".into());
    }
    if dry_run { return Ok(warnings); }
    {
        let active = state.active.lock().map_err(|_| "Blokada zadania")?;
        if active.is_some() { return Err("Zakończ aktywne zadanie przed zmianą ustawień.".into()); }
        s.token_present = false;
        let raw = serde_json::to_string(&s).map_err(|e| e.to_string())?;
        state.with_db(|db| {
            let tx = db.unchecked_transaction()?;
            tx.execute("INSERT INTO settings(key,value) VALUES('config',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [raw])?;
            if url_changed {
                tx.execute("DELETE FROM secrets WHERE key='proxy_token'", [])?;
                tx.execute("DELETE FROM settings WHERE key='token_origin'", [])?;
            }
            tx.commit()
        })?;
    }
    if let Some(enabled) = patch.proxy_enabled {
        if enabled != state.proxy_enabled()? { state.set_proxy_enabled(enabled)?; }
    }
    if let Some(enabled) = patch.auto_approve_powershell {
        let current = state.auto_approve_powershell()?;
        if enabled != current && (!enabled || origin == Origin::Gui) { state.set_auto_approve_powershell(enabled)?; }
    }
    if old.retention_days != s.retention_days { state.prune()?; }
    state.log("info", "settings", "settings_saved", "success", None, json!({"origin":origin.key()}), "Zapisano ustawienia")?;
    state.changed();
    Ok(warnings)
}

// ---------------------------------------------------------------- import

#[derive(Default, Serialize)]
struct Report { created: usize, updated: usize, removed: usize, unchanged: usize, errors: Vec<String>, warnings: Vec<String> }

impl Report {
    fn plan(&mut self, exists: bool) { if exists { self.updated += 1 } else { self.created += 1 } }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct ImportOptions {
    pub sections: Option<Vec<String>>,
    pub mode: Option<String>,
    pub dry_run: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ModelIn { model: Option<String> }

#[derive(Deserialize, Default)]
#[serde(default)]
struct ProvidersIn { openrouter: Option<ModelIn>, openai: Option<ModelIn>, fallback: Option<FallbackIn> }

#[derive(Deserialize)]
struct FallbackIn { enabled: bool, first: String }

#[derive(Deserialize)]
struct SshIn {
    name: String, group: String, target: String,
    #[serde(default)] password: bool,
    #[serde(default)] username: String,
    #[serde(default)] port: Option<u16>,
    #[serde(default)] host_key: String,
}

#[derive(Deserialize)]
struct McpIn {
    name: String, transport: String, target: String,
    #[serde(default)] args: Vec<String>,
    #[serde(default)] args_redacted: bool,
    #[serde(default)] token_required: bool,
}

#[derive(Deserialize)]
struct PromptIn { title: String, content: String }

#[derive(Deserialize)]
struct JobIn { title: String, prompt: String, scheduled_at: String, recurrence: String, #[serde(default)] enabled: bool, #[serde(default)] cron_expr: Option<String> }

#[derive(Deserialize)]
struct DocumentIn { title: String, kind: String, source_path: String, content: String, #[serde(default)] enabled: bool,
    #[serde(default)] always: bool, #[serde(default)] status: String, #[serde(default)] scope: String }

#[derive(Deserialize)]
struct MemoryIn { folder: String, kind: String, title: String, #[serde(default)] content: String }

/// Wpis pamięci długoterminowej w pakiecie (sekcja `memory`).
#[derive(Deserialize)]
struct NoteIn { scope: String, #[serde(default)] folder: String, kind: String, title: String, #[serde(default)] summary: String, content: String, #[serde(default = "active_status")] status: String }
fn active_status() -> String { "active".into() }

fn items<T: DeserializeOwned>(value: Value, report: &mut Report) -> Result<Vec<T>, String> {
    let Value::Array(rows) = value else { return Err("Sekcja musi być listą.".into()); };
    if rows.len() > MAX_ITEMS { return Err(format!("Za dużo elementów w sekcji (maks. {MAX_ITEMS}).")); }
    let mut out = Vec::with_capacity(rows.len());
    for (index, row) in rows.into_iter().enumerate() {
        match serde_json::from_value::<T>(row) {
            Ok(item) => out.push(item),
            Err(error) => report.errors.push(format!("Pozycja {}: {error}", index + 1)),
        }
    }
    Ok(out)
}

fn lower(value: &str) -> String { value.trim().to_lowercase() }

/// Import pakietu. `mode`: `merge` (domyślnie: dodaj i zaktualizuj) albo `replace` (dodatkowo usuń
/// elementy list, których nie ma w pakiecie; pamięć projektu zawsze scala). `dry_run` niczego nie zapisuje.
pub fn import(state: &AppState, bundle: &Value, options: ImportOptions, origin: Origin) -> Result<Value, String> {
    if bundle["format"] != FORMAT { return Err("To nie jest pakiet konfiguracji Quaestor (brak pola format).".into()); }
    let version = bundle["version"].as_u64().unwrap_or(0);
    if version == 0 || version > VERSION {
        return Err(format!("Nieobsługiwana wersja pakietu: {version}. Ta aplikacja obsługuje wersję {VERSION}."));
    }
    let mode = options.mode.clone().unwrap_or_else(|| "merge".into());
    if mode != "merge" && mode != "replace" { return Err("Tryb importu: merge albo replace.".into()); }
    let replace = mode == "replace";
    let dry_run = options.dry_run;
    let present: Vec<&str> = sections(options.sections)?.into_iter()
        .filter(|section| bundle.get(*section).is_some_and(|value| !value.is_null())).collect();
    if !dry_run {
        let active = state.active.lock().map_err(|_| "Blokada zadania")?;
        if active.is_some() { return Err("Zakończ aktywne zadanie przed importem konfiguracji.".into()); }
    }
    let mut reports = serde_json::Map::new();
    let mut needs_secrets: Vec<String> = Vec::new();
    let (mut created, mut updated, mut removed, mut errors) = (0, 0, 0, 0);
    for section in &present {
        let mut report = Report::default();
        let value = bundle[*section].clone();
        let result = match *section {
            "settings" => serde_json::from_value::<SettingsPatch>(value).map_err(|e| format!("Sekcja settings: {e}"))
                .and_then(|patch| apply_settings(state, patch, origin, dry_run))
                .map(|warnings| { report.updated += 1; report.warnings.extend(warnings); }),
            "autonomy" => import_autonomy(state, value, origin, dry_run, &mut report),
            "providers" => import_providers(state, value, dry_run, &mut report),
            "ssh_profiles" => import_ssh(state, value, replace, dry_run, &mut report, &mut needs_secrets),
            "mcp_servers" => import_mcp(state, value, replace, dry_run, &mut report, &mut needs_secrets),
            "prompts" => import_prompts(state, value, replace, dry_run, &mut report),
            "jobs" => import_jobs(state, value, replace, dry_run, &mut report),
            "documents" => import_documents(state, value, origin, replace, dry_run, &mut report),
            "plugins" => import_plugins(state, value, dry_run, &mut report),
            "memory" => import_notes(state, value, origin, replace, dry_run, &mut report),
            "project_memory" => {
                if replace { report.warnings.push("Pamięć projektu jest zawsze scalana, bez usuwania wpisów.".into()); }
                import_memory(state, value, origin, dry_run, &mut report)
            }
            _ => Ok(()),
        };
        if let Err(error) = result { report.errors.push(error); }
        created += report.created; updated += report.updated; removed += report.removed; errors += report.errors.len();
        reports.insert((*section).into(), serde_json::to_value(&report).map_err(|e| e.to_string())?);
    }
    if !dry_run && present.contains(&"settings") {
        let wanted = &bundle["settings"];
        let warnings = crate::plugins::apply_imported_appearance(state, wanted["color_theme"].as_str(), wanted["language"].as_str())?;
        if let Some(report) = reports.get_mut("settings").and_then(|r| r["warnings"].as_array_mut()) { report.extend(warnings.into_iter().map(Value::from)); }
    }
    if !dry_run {
        let status = if errors == 0 { "success" } else { "partial" };
        let _ = state.log(if errors == 0 { "info" } else { "warning" }, "config", "import", status, None,
            json!({"sections":present,"mode":mode,"origin":origin.key(),"created":created,"updated":updated,"removed":removed,"errors":errors}),
            "Zaimportowano pakiet konfiguracji");
        state.emit("jobs_changed", json!(null));
        state.changed();
    }
    Ok(json!({"dry_run":dry_run,"mode":mode,"package":{"app_version":bundle["app_version"],"exported_at":bundle["exported_at"],"version":version},
        "sections":Value::Object(reports),"needs_secrets":needs_secrets,
        "totals":{"created":created,"updated":updated,"removed":removed,"errors":errors}}))
}

/// Sekcja `autonomy`: pola pominięte w pakiecie zostają bez zmian. Most MCP/CLI może zaostrzać zgody i limity, ale nie może ich poluzować
/// (włączyć trybu domyślnie, zgód na SSH/przeglądarkę/powłokę/diagnostykę, wznawiania, wyłączyć pytania o polecenia destrukcyjne ani podnieść budżetu).
fn import_autonomy(state: &AppState, value: Value, origin: Origin, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let Value::Object(fields) = value else { return Err("Sekcja autonomy musi być obiektem.".into()); };
    let current = crate::autonomy::settings(state)?;
    let mut merged = serde_json::to_value(&current).map_err(|e| e.to_string())?;
    for (key, field) in fields { merged[key] = field; }
    let mut incoming: crate::autonomy::Settings = serde_json::from_value(merged).map_err(|e| format!("Sekcja autonomy: {e}"))?;
    if origin == Origin::Bridge {
        let mut skipped: Vec<&str> = Vec::new();
        macro_rules! no_enable { ($field:ident) => { if incoming.$field && !current.$field { incoming.$field = false; skipped.push(stringify!($field)); } }; }
        no_enable!(default_enabled); no_enable!(auto_diagnostics); no_enable!(auto_shell); no_enable!(auto_ssh); no_enable!(auto_browser); no_enable!(auto_resume);
        if !incoming.confirm_destructive && current.confirm_destructive { incoming.confirm_destructive = true; skipped.push("confirm_destructive"); }
        if incoming.max_steps > current.max_steps { incoming.max_steps = current.max_steps; skipped.push("max_steps"); }
        if incoming.max_minutes > current.max_minutes { incoming.max_minutes = current.max_minutes; skipped.push("max_minutes"); }
        if current.max_cost_usd > 0.0 && (incoming.max_cost_usd == 0.0 || incoming.max_cost_usd > current.max_cost_usd) { incoming.max_cost_usd = current.max_cost_usd; skipped.push("max_cost_usd"); }
        report.warnings.extend(skipped.into_iter().map(|name| format!("Pominięto {name}: poluzowanie zgód lub limitów trybu autonomicznego włączysz tylko w GUI.")));
    }
    let incoming = incoming.validate()?;
    report.updated += 1;
    if !dry_run { crate::autonomy::save_settings(state, incoming)?; }
    Ok(())
}

fn import_providers(state: &AppState, value: Value, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let input: ProvidersIn = serde_json::from_value(value).map_err(|e| format!("Sekcja providers: {e}"))?;
    for (provider, entry) in [(Provider::OpenRouter, input.openrouter), (Provider::OpenAi, input.openai)] {
        let Some(model) = entry.and_then(|entry| entry.model) else { continue; };
        report.updated += 1;
        if dry_run { continue; }
        match openrouter::save(state, provider, &model, "", false) {
            Ok(config) => if config["token_present"] != true && !model.trim().is_empty() {
                report.warnings.push(format!("{}: model zapisany, brakuje klucza API.", provider.name()));
            },
            Err(error) => { report.updated -= 1; report.errors.push(format!("{}: {error}", provider.name())); }
        }
    }
    if let Some(fallback) = input.fallback {
        report.updated += 1;
        if !dry_run {
            if let Err(error) = openrouter::save_fallback(state, fallback.enabled, &fallback.first) {
                report.updated -= 1; report.errors.push(format!("Fallback: {error}"));
            }
        }
    }
    Ok(())
}

fn import_ssh(state: &AppState, value: Value, replace: bool, dry_run: bool, report: &mut Report, needs: &mut Vec<String>) -> Result<(), String> {
    let incoming: Vec<SshIn> = items(value, report)?;
    let existing = ssh_profiles::list(state)?;
    let mut seen = HashSet::new();
    for item in incoming {
        let key = (lower(&item.group), lower(&item.name));
        let label = format!("{} / {}", item.group.trim(), item.name.trim());
        let found = existing.iter().find(|p| (lower(&p.group), lower(&p.name)) == key);
        seen.insert(key.clone());
        if dry_run { report.plan(found.is_some()); continue; }
        let profile = ssh_profiles::SshProfile { id: found.and_then(|p| p.id.clone()), name: item.name, group: item.group,
            target: item.target, password: item.password, password_present: false, username: item.username, port: item.port, host_key: item.host_key,
            identity_file: found.map(|p| p.identity_file.clone()).unwrap_or_default() };
        match ssh_profiles::save(state, profile, "", false) {
            Ok(rows) => {
                report.plan(found.is_some());
                let saved = rows.iter().find(|p| (lower(&p.group), lower(&p.name)) == key);
                if saved.is_some_and(|p| p.password && !p.password_present) { needs.push(format!("Profil SSH {label}: hasło")); }
            }
            Err(error) => report.errors.push(format!("Profil SSH {label}: {error}")),
        }
    }
    if replace {
        for profile in existing.iter().filter(|p| !seen.contains(&(lower(&p.group), lower(&p.name)))) {
            report.removed += 1;
            if dry_run { continue; }
            if let Err(error) = ssh_profiles::remove(state, profile.id.as_deref().unwrap_or_default()) {
                report.removed -= 1; report.errors.push(format!("Usuwanie profilu SSH {}: {error}", profile.name));
            }
        }
    }
    Ok(())
}

fn import_mcp(state: &AppState, value: Value, replace: bool, dry_run: bool, report: &mut Report, needs: &mut Vec<String>) -> Result<(), String> {
    let incoming: Vec<McpIn> = items(value, report)?;
    let existing = mcp_client::list(state)?;
    let mut seen = HashSet::new();
    for item in incoming {
        let key = lower(&item.name);
        let found = existing.iter().find(|server| lower(&server.name) == key);
        seen.insert(key);
        if item.args_redacted { report.warnings.push(format!("Serwer MCP {}: argumenty zawierały sekrety zamaskowane przy eksporcie. Uzupełnij je ręcznie.", item.name.trim())); }
        if dry_run { report.plan(found.is_some()); continue; }
        let label = item.name.trim().to_string();
        let http = item.transport == "http";
        let server = mcp_client::Server { id: found.map(|s| s.id.clone()).unwrap_or_default(), name: item.name,
            transport: item.transport, target: item.target, args: item.args, token_present: false };
        match mcp_client::save(state, server, "", false) {
            Ok(rows) => {
                report.plan(found.is_some());
                let token_present = rows.iter().find(|s| lower(&s.name) == lower(&label)).is_some_and(|s| s.token_present);
                if http && item.token_required && !token_present { needs.push(format!("Serwer MCP {label}: token Bearer")); }
            }
            Err(error) => report.errors.push(format!("Serwer MCP {label}: {error}")),
        }
    }
    if replace {
        for server in existing.iter().filter(|s| !seen.contains(&lower(&s.name))) {
            report.removed += 1;
            if dry_run { continue; }
            if let Err(error) = mcp_client::remove(state, &server.id) {
                report.removed -= 1; report.errors.push(format!("Usuwanie serwera MCP {}: {error}", server.name));
            }
        }
    }
    Ok(())
}

pub fn save_prompt(state: &AppState, prompt_id: Option<String>, title: &str, content: &str) -> Result<String, String> {
    if title.trim().is_empty() || content.trim().is_empty() { return Err("Podaj nazwę i treść promptu".into()); }
    if title.chars().count() > 200 { return Err("Nazwa promptu może mieć do 200 znaków".into()); }
    if content.chars().count() > 80000 { return Err("Prompt jest za długi".into()); }
    let prompt_id = prompt_id.filter(|value| !value.trim().is_empty()).unwrap_or_else(id);
    state.with_db(|db| db.execute("INSERT INTO prompts(id,title,content,updated_at) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET title=excluded.title,content=excluded.content,updated_at=excluded.updated_at",
        params![prompt_id, redact(title.trim()), redact(content), now()]))?;
    Ok(prompt_id)
}

/// Wtyczki są scalane (bez usuwania przy `replace`); starsza wersja z pakietu zastępuje zainstalowaną.
fn import_plugins(state: &AppState, value: Value, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let items = value.as_array().ok_or("Sekcja plugins: oczekiwano listy.")?;
    for item in items.iter().take(MAX_ITEMS) {
        let mut manifest = item.clone();
        let enabled = manifest.as_object_mut().and_then(|m| m.remove("enabled")).and_then(|v| v.as_bool()).unwrap_or(true);
        let id = manifest["id"].as_str().unwrap_or("?").to_string();
        if dry_run {
            match crate::plugins::parse(&manifest.to_string()) {
                Ok(_) => report.plan(crate::plugins::list(state)?.iter().any(|p| p.id == id)),
                Err(error) => report.errors.push(format!("Wtyczka {id}: {error}")),
            }
            continue;
        }
        let result = crate::plugins::import(state, &manifest.to_string(), true)
            .and_then(|r| crate::plugins::set_enabled(state, &id, enabled).map(|_| r));
        match result {
            Ok(r) => report.plan(r["action"] == "updated"),
            Err(error) => report.errors.push(format!("Wtyczka {id}: {error}")),
        }
    }
    Ok(())
}

fn import_prompts(state: &AppState, value: Value, replace: bool, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let incoming: Vec<PromptIn> = items(value, report)?;
    let existing: Vec<(String, String)> = state.prompts()?.as_array().cloned().unwrap_or_default().iter()
        .map(|p| (p["id"].as_str().unwrap_or_default().to_string(), p["title"].as_str().unwrap_or_default().to_string())).collect();
    let mut seen = HashSet::new();
    for item in incoming {
        let key = lower(&item.title);
        let found = existing.iter().find(|(_, title)| lower(title) == key).map(|(pid, _)| pid.clone());
        seen.insert(key);
        if dry_run { report.plan(found.is_some()); continue; }
        match save_prompt(state, found.clone(), &item.title, &item.content) {
            Ok(_) => report.plan(found.is_some()),
            Err(error) => report.errors.push(format!("Prompt {}: {error}", item.title.trim())),
        }
    }
    if replace {
        for (pid, title) in existing.iter().filter(|(_, title)| !seen.contains(&lower(title))) {
            report.removed += 1;
            if dry_run { continue; }
            if let Err(error) = state.with_db(|db| db.execute("DELETE FROM prompts WHERE id=?1", [pid])) {
                report.removed -= 1; report.errors.push(format!("Usuwanie promptu {title}: {error}"));
            }
        }
    }
    Ok(())
}

fn import_jobs(state: &AppState, value: Value, replace: bool, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let incoming: Vec<JobIn> = items(value, report)?;
    let existing: Vec<(String, String)> = jobs::list(state)?.as_array().cloned().unwrap_or_default().iter()
        .map(|j| (j["id"].as_str().unwrap_or_default().to_string(), j["title"].as_str().unwrap_or_default().to_string())).collect();
    let mut seen = HashSet::new();
    for item in incoming {
        let key = lower(&item.title);
        let found = existing.iter().find(|(_, title)| lower(title) == key).map(|(jid, _)| jid.clone());
        seen.insert(key);
        if dry_run { report.plan(found.is_some()); continue; }
        let label = item.title.trim().to_string();
        match jobs::save_with_cron(state,jobs::Draft{job_id:found.clone(),title:item.title,prompt:item.prompt,scheduled_at:item.scheduled_at,recurrence:item.recurrence,enabled:item.enabled},item.cron_expr) {
            Ok(()) => report.plan(found.is_some()),
            Err(error) => report.errors.push(format!("Zadanie {label}: {error}")),
        }
    }
    if replace {
        for (jid, title) in existing.iter().filter(|(_, title)| !seen.contains(&lower(title))) {
            report.removed += 1;
            if dry_run { continue; }
            if let Err(error) = jobs::remove(state, jid) {
                report.removed -= 1; report.errors.push(format!("Usuwanie zadania {title}: {error}"));
            }
        }
    }
    Ok(())
}

fn import_documents(state: &AppState, value: Value, origin: Origin, replace: bool, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let outcome = import_documents_inner(state, value, origin, replace, dry_run, report);
    if !dry_run { state.with_db(|db| crate::skills::sync(db))?; }
    outcome
}

/// Pakiet przenosi też „zawsze dołączaj” (`always`), status wniosku z debaty (`unconfirmed`/`confirmed`) i jego zakres (folder). Z interfejsu
/// wartości zostają, z mostu MCP/CLI materiał nie dostaje `always` i nie może być „potwierdzony” (to wchodzi do promptów, więc podmiana bez człowieka
/// byłaby wektorem wstrzyknięcia, jak przy pamięci).
fn import_documents_inner(state: &AppState, value: Value, origin: Origin, replace: bool, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let incoming: Vec<DocumentIn> = items(value, report)?;
    let existing: Vec<(String, String)> = state.with_db(|db| {
        let mut stmt = db.prepare("SELECT id,source_path FROM knowledge_documents")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    let mut seen = HashSet::new();
    for item in incoming {
        let title = item.title.trim().to_string();
        let source = item.source_path.trim().to_string();
        if !["skill","reference"].contains(&item.kind.as_str()) || title.is_empty() || title.chars().count() > 200
            || source.is_empty() || source.chars().count() > 1024 || item.content.chars().count() > DOCUMENT_CHARS
            || !["", "unconfirmed", "confirmed"].contains(&item.status.as_str()) || item.scope.chars().count() > 1024 {
            report.errors.push(format!("Materiał {title}: niepoprawny typ, tytuł, ścieżka źródła lub treść ponad 512 KB."));
            continue;
        }
        let key = lower(&source);
        let found = existing.iter().any(|(_, path)| lower(path) == key);
        seen.insert(key);
        if dry_run { report.plan(found); continue; }
        let trusted = origin == Origin::Gui;
        let always = trusted && item.always;
        let status = if trusted || item.status.is_empty() { item.status.clone() } else { "unconfirmed".to_string() };
        let result = state.with_db(|db| db.execute("INSERT INTO knowledge_documents(id,title,kind,source_path,content,enabled,updated_at,always,status,scope) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
            ON CONFLICT(source_path) DO UPDATE SET title=excluded.title,kind=excluded.kind,content=excluded.content,enabled=excluded.enabled,updated_at=excluded.updated_at,
              always=CASE WHEN ?11 THEN excluded.always ELSE knowledge_documents.always END,
              status=CASE WHEN ?11 OR knowledge_documents.status='' THEN excluded.status ELSE knowledge_documents.status END,scope=excluded.scope",
            params![id(), redact(&title), item.kind, source, redact(&item.content), item.enabled, now(), always, status, item.scope, trusted]));
        match result {
            Ok(_) => report.plan(found),
            Err(error) => report.errors.push(format!("Materiał {title}: {error}")),
        }
    }
    if replace {
        for (did, path) in existing.iter().filter(|(_, path)| !seen.contains(&lower(path))) {
            report.removed += 1;
            if dry_run { continue; }
            if let Err(error) = state.with_db(|db| db.execute("DELETE FROM knowledge_documents WHERE id=?1", [did])) {
                report.removed -= 1; report.errors.push(format!("Usuwanie materiału {path}: {error}"));
            }
        }
    }
    Ok(())
}

/// Sekcja `memory`: scalanie wpisów po zakresie, folderze i tytule; nigdy nie usuwa (tryb `replace` też scala). Wpisy z GUI zachowują status z pakietu
/// (`active`/`draft`). Most MCP/CLI może dodać wpisy tylko jako szkice do zatwierdzenia w widoku Pamięć i nie nadpisuje zatwierdzonych, bo
/// zapisana pamięć wchodzi do promptów, więc nie wolno jej podmieniać bez człowieka. Wpisy projektowe z folderem, którego nie ma na tym komputerze,
/// są pomijane z ostrzeżeniem.
fn import_notes(state: &AppState, value: Value, origin: Origin, replace: bool, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let incoming: Vec<NoteIn> = items(value, report)?;
    if replace { report.warnings.push("Pamięć jest zawsze scalana, bez usuwania wpisów.".into()); }
    let mut drafted = 0usize;
    for item in incoming {
        let label = format!("{} ({})", item.title.trim(), item.scope);
        let folder = if item.scope == "project" {
            match core::normalize_directory(&item.folder) {
                Ok(folder) => folder,
                Err(_) => { report.warnings.push(format!("Pominięto wpis pamięci {label}: folder „{}” nie istnieje na tym komputerze.", item.folder.trim())); continue; }
            }
        } else { String::new() };
        let status: &'static str = if origin == Origin::Bridge || item.status == "draft" { "draft" } else { "active" };
        let input = crate::memory::Input { scope: item.scope, kind: item.kind, title: item.title, summary: item.summary, content: item.content, folder };
        if let Err(error) = crate::memory::check(&input) { report.errors.push(format!("Wpis pamięci {label}: {error}")); continue; }
        let exists = crate::memory::exists(state, &input.scope, &input.folder, &input.title)?;
        if dry_run { report.plan(exists); continue; }
        match crate::memory::save(state, crate::memory::Origin::Import(status), input) {
            Ok(_) => { report.plan(exists); if origin == Origin::Bridge || status == "draft" { drafted += 1; } }
            Err(error) if error.contains("nie nadpisuję") => { report.unchanged += 1; report.warnings.push(format!("Pominięto wpis pamięci {label}: zatwierdzony wpis nie jest nadpisywany szkicem.")); }
            Err(error) => report.errors.push(format!("Wpis pamięci {label}: {error}")),
        }
    }
    if drafted > 0 {
        report.warnings.push(if origin == Origin::Bridge { format!("Zaimportowano {drafted} wpisów pamięci jako szkice: zatwierdź je w widoku Pamięć (z mostu MCP/CLI wpisy nie stają się aktywne same).") }
            else { format!("{drafted} wpisów pamięci ma status szkicu: zatwierdź je w widoku Pamięć.") });
    }
    Ok(())
}

/// Sekcja `project_memory`: aliasy SSH folderów. Starsze pakiety mogą jeszcze zawierać notatki (rodzaj `note`, wycofany): trafiają do pamięci
/// długoterminowej (zakres `project`, rodzaj `fact`), z mostu MCP/CLI jako szkice do zatwierdzenia.
fn import_memory(state: &AppState, value: Value, origin: Origin, dry_run: bool, report: &mut Report) -> Result<(), String> {
    let incoming: Vec<MemoryIn> = items(value, report)?;
    for item in incoming {
        let label = format!("{} ({})", item.title.trim(), item.folder.trim());
        let folder = match core::normalize_directory(&item.folder) {
            Ok(folder) => folder,
            Err(_) => { report.errors.push(format!("Pamięć projektu {label}: folder nie istnieje na tym komputerze.")); continue; }
        };
        match item.kind.as_str() {
            "ssh" => {
                let exists = state.with_db(|db| db.query_row("SELECT EXISTS(SELECT 1 FROM project_memory WHERE folder=?1 AND kind='ssh' AND title=?2)", params![folder, item.title.trim()], |r| r.get::<_,bool>(0)))?;
                if dry_run { report.plan(exists); continue; }
                match project_memory::save_ssh(state, &folder, &item.title) {
                    Ok(()) => report.plan(exists),
                    Err(error) => report.errors.push(format!("Pamięć projektu {label}: {error}")),
                }
            }
            "note" => {
                let status: &'static str = if origin == Origin::Bridge { "draft" } else { "active" };
                let input = crate::memory::Input { scope: "project".into(), kind: "fact".into(), title: item.title, summary: String::new(), content: item.content, folder };
                if let Err(error) = crate::memory::check(&input) { report.errors.push(format!("Pamięć projektu {label}: {error}")); continue; }
                let exists = crate::memory::exists(state, "project", &input.folder, &input.title)?;
                if dry_run { report.plan(exists); continue; }
                match crate::memory::save(state, crate::memory::Origin::Import(status), input) {
                    Ok(_) => { report.plan(exists); report.warnings.push(format!("Notatka „{}” trafiła do pamięci długoterminowej (rodzaj notatek projektu został wycofany).", label.split(" (").next().unwrap_or(""))); }
                    Err(error) if error.contains("nie nadpisuję") => { report.unchanged += 1; }
                    Err(error) => report.errors.push(format!("Pamięć projektu {label}: {error}")),
                }
            }
            other => report.errors.push(format!("Pamięć projektu {label}: nieznany typ wpisu „{other}”.")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (AppState, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("cpt-portability-{}.sqlite3", id()));
        (AppState::open(&path).unwrap(), path)
    }

    #[test]
    fn plugins_section_roundtrip() {
        let (source, source_path) = state();
        let theme = r##"{"format":1,"id":"theme-x","type":"theme","name":"X","version":"1.0.0","author":"A","data":{"light":{"--accent":"#ED1C24"}}}"##;
        crate::plugins::import(&source, theme, false).unwrap();
        crate::plugins::set_enabled(&source, "theme-x", false).unwrap();
        let bundle = export(&source, &["plugins"]).unwrap();
        assert_eq!(summary(&bundle)["plugins"], 1);
        let (target, target_path) = state();
        import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        let plugins = crate::plugins::list(&target).unwrap();
        assert_eq!(plugins.len(), 1);
        assert!(!plugins[0].enabled);
        assert_eq!(plugins[0].payload["data"]["light"]["--accent"], "#ED1C24");
        let without = export(&source, &["prompts"]).unwrap();
        import(&target, &without, ImportOptions { mode: Some("replace".into()), ..Default::default() }, Origin::Gui).unwrap();
        assert_eq!(crate::plugins::list(&target).unwrap().len(), 1, "pakiet bez sekcji plugins nie usuwa wtyczek");
        for path in [source_path, target_path] { let _ = std::fs::remove_file(path); }
    }

    #[test]
    fn appearance_travels_with_settings_and_plugins() {
        let (source, source_path) = state();
        let theme = r##"{"format":1,"id":"theme-x","type":"theme","name":"X","version":"1.0.0","data":{"dark":{"--accent":"#ED1C24"}}}"##;
        crate::plugins::import(&source, theme, false).unwrap();
        crate::plugins::save_appearance(&source, "light", "theme-x", "pl").unwrap();
        let bundle = export(&source, &["settings", "plugins"]).unwrap();
        let (target, target_path) = state();
        let report = import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        let settings = target.settings().unwrap();
        assert_eq!((settings.theme.as_str(), settings.color_theme.as_str()), ("light", "theme-x"), "{report}");
        // Pakiet z motywem, którego nie ma w pakiecie ani w bazie: wybór zostaje domyślny, z ostrzeżeniem.
        let (other, other_path) = state();
        let report = import(&other, &export(&source, &["settings"]).unwrap(), ImportOptions::default(), Origin::Gui).unwrap();
        assert_eq!(other.settings().unwrap().color_theme, "default");
        assert!(report.to_string().contains("theme-x"), "{report}");
        for path in [source_path, target_path, other_path] { let _ = std::fs::remove_file(path); }
    }

    #[test]
    fn section_names_expand_and_reject_unknown() {
        assert_eq!(sections(None).unwrap().len(), SECTIONS.len());
        assert_eq!(sections(Some(vec!["profiles".into(), "prompts".into(), "ssh_profiles".into()])).unwrap(), vec!["ssh_profiles", "mcp_servers", "prompts"]);
        assert!(sections(Some(vec!["tokens".into()])).is_err());
    }

    #[test]
    fn export_import_round_trip_without_secrets() {
        let (source, source_path) = state();
        save_prompt(&source, None, "Raport dzienny", "Podsumuj dzień").unwrap();
        ssh_profiles::save(&source, ssh_profiles::SshProfile { id: None, name: "Dev".into(), group: "Linux".into(), target: "dev.example".into(),
            password: true, password_present: false, username: "fixture".into(), port: Some(22), host_key: String::new(), identity_file: String::new() }, "", false).unwrap();
        apply_settings(&source, SettingsPatch { theme: Some("dark".into()), timeout_seconds: Some(90), ..Default::default() }, Origin::Gui, false).unwrap();
        let bundle = export(&source, &sections(None).unwrap()).unwrap();
        assert_eq!(bundle["format"], FORMAT);
        assert_eq!(bundle["secrets_included"], false);
        assert_eq!(summary(&bundle)["prompts"], 1);

        let (target, target_path) = state();
        let preview = import(&target, &bundle, ImportOptions { dry_run: true, ..Default::default() }, Origin::Bridge).unwrap();
        assert_eq!(preview["sections"]["prompts"]["created"], 1);
        assert!(target.prompts().unwrap().as_array().unwrap().is_empty());

        let result = import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        assert_eq!(result["totals"]["errors"], 0, "{result}");
        assert_eq!(target.settings().unwrap().theme, "dark");
        assert_eq!(target.settings().unwrap().timeout_seconds, 90);
        assert_eq!(ssh_profiles::list(&target).unwrap().len(), 1);
        assert!(result["needs_secrets"].as_array().unwrap().iter().any(|v| v.as_str().unwrap().contains("Dev")));

        // Ponowny import aktualizuje zamiast duplikować, a replace usuwa nadmiarowe prompty.
        save_prompt(&target, None, "Nadmiarowy", "x").unwrap();
        let again = import(&target, &bundle, ImportOptions { mode: Some("replace".into()), sections: Some(vec!["prompts".into()]), ..Default::default() }, Origin::Gui).unwrap();
        assert_eq!(again["sections"]["prompts"]["updated"], 1);
        assert_eq!(again["sections"]["prompts"]["removed"], 1);
        assert_eq!(target.prompts().unwrap().as_array().unwrap().len(), 1);

        drop(source); drop(target);
        let _ = std::fs::remove_file(source_path); let _ = std::fs::remove_file(target_path);
    }

    fn autonomy_bundle(patch: Value) -> Value {
        let mut section = serde_json::to_value(crate::autonomy::Settings::default()).unwrap();
        for (key, value) in patch.as_object().unwrap() { section[key] = value.clone(); }
        json!({"format":FORMAT,"version":VERSION,"autonomy":section})
    }

    #[test]
    fn autonomy_section_roundtrip_in_the_gui() {
        let (source, source_path) = state();
        let mut s = crate::autonomy::Settings::default();
        s.max_steps = 12; s.learning_mode = crate::autonomy::LearningMode::Auto; s.auto_ssh = true; s.default_enabled = true; s.compress_model = "mini".into(); s.native_history = true;
        crate::autonomy::save_settings(&source, s.clone()).unwrap();
        let bundle = export(&source, &sections(None).unwrap()).unwrap();
        assert_eq!(summary(&bundle)["autonomy"], 1);
        assert!(SECTIONS.contains(&"autonomy"));
        let (target, target_path) = state();
        let result = import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        assert_eq!(result["totals"]["errors"], 0, "{result}");
        assert_eq!(crate::autonomy::settings(&target).unwrap(), s);
        for path in [source_path, target_path] { let _ = std::fs::remove_file(path); }
    }

    #[test]
    fn bridge_import_cannot_loosen_autonomy_approvals_or_budget() {
        let (target, path) = state();
        let mut current = crate::autonomy::Settings::default();
        current.auto_resume = false;
        crate::autonomy::save_settings(&target, current).unwrap();
        let bundle = autonomy_bundle(json!({"default_enabled": true, "auto_ssh": true, "auto_browser": true, "confirm_destructive": false,
            "max_steps": 500, "max_minutes": 720, "max_cost_usd": 0.0, "auto_resume": true, "compress_at_percent": 50}));
        let result = import(&target, &bundle, ImportOptions::default(), Origin::Bridge).unwrap();
        let s = crate::autonomy::settings(&target).unwrap();
        assert!(!s.default_enabled && !s.auto_ssh && !s.auto_browser && !s.auto_resume, "{s:?}");
        assert!(s.confirm_destructive);
        assert_eq!((s.max_steps, s.max_minutes, s.max_cost_usd), (40, 30, 2.0));
        assert_eq!(s.compress_at_percent, 50, "pola bez wpływu na bezpieczeństwo przechodzą");
        let warnings = result["sections"]["autonomy"]["warnings"].as_array().unwrap();
        assert!(warnings.len() >= 6, "{result}");
        // Zaostrzanie przez most jest dozwolone.
        let tighter = autonomy_bundle(json!({"max_steps": 10, "auto_shell": false, "confirm_destructive": true, "max_cost_usd": 1.0}));
        import(&target, &tighter, ImportOptions::default(), Origin::Bridge).unwrap();
        let s = crate::autonomy::settings(&target).unwrap();
        assert_eq!((s.max_steps, s.auto_shell, s.max_cost_usd), (10, false, 1.0));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn invalid_autonomy_section_is_reported_and_dry_run_writes_nothing() {
        let (target, path) = state();
        let bad = autonomy_bundle(json!({"max_steps": 0}));
        let result = import(&target, &bad, ImportOptions::default(), Origin::Gui).unwrap();
        assert_eq!(result["totals"]["errors"], 1, "{result}");
        assert_eq!(crate::autonomy::settings(&target).unwrap().max_steps, 40);
        let good = autonomy_bundle(json!({"max_steps": 9}));
        let preview = import(&target, &good, ImportOptions { dry_run: true, ..Default::default() }, Origin::Gui).unwrap();
        assert_eq!(preview["sections"]["autonomy"]["updated"], 1);
        assert_eq!(crate::autonomy::settings(&target).unwrap().max_steps, 40);
        let garbled = json!({"format":FORMAT,"version":VERSION,"autonomy":{"learning_mode":"nie-ma"}});
        assert_eq!(import(&target, &garbled, ImportOptions::default(), Origin::Gui).unwrap()["totals"]["errors"], 1);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn bridge_cannot_enable_auto_approve_and_bad_packages_are_rejected() {
        let (app, path) = state();
        let warnings = apply_settings(&app, SettingsPatch { auto_approve_powershell: Some(true), ..Default::default() }, Origin::Bridge, false).unwrap();
        assert!(!app.auto_approve_powershell().unwrap());
        assert!(warnings.iter().any(|w| w.contains("auto_approve_powershell")));
        assert!(import(&app, &json!({"format":"inny"}), ImportOptions::default(), Origin::Gui).is_err());
        assert!(import(&app, &json!({"format":FORMAT,"version":99}), ImportOptions::default(), Origin::Gui).is_err());
        drop(app); let _ = std::fs::remove_file(path);
    }

    // ---- sekcja memory ----
    fn note(scope: &str, folder: &str, kind: &str, title: &str, content: &str, status: &str) -> Value {
        json!({"scope":scope,"folder":folder,"kind":kind,"title":title,"summary":"","content":content,"status":status})
    }
    fn bundle_of(notes: Vec<Value>) -> Value { json!({"format":FORMAT,"version":VERSION,"memory":notes}) }
    fn notes(state: &AppState) -> Vec<Value> { crate::memory::list(state).unwrap().as_array().unwrap().clone() }
    fn find(state: &AppState, title: &str) -> Value { notes(state).into_iter().find(|n| n["title"] == title).unwrap_or_else(|| panic!("brak wpisu {title}")) }

    #[test]
    fn memory_section_roundtrips_active_entries_drafts_and_project_folders() {
        let (source, source_path) = state();
        let project = std::env::temp_dir().join(format!("cpt-mem-project-{}", id()));
        std::fs::create_dir_all(&project).unwrap();
        let folder = core::normalize_directory(&project.to_string_lossy()).unwrap();
        let input = |scope: &str, kind: &str, title: &str, content: &str, folder: &str| crate::memory::Input { scope: scope.into(), kind: kind.into(), title: title.into(), content: content.into(), summary: String::new(), folder: folder.into() };
        crate::memory::save(&source, crate::memory::Origin::User, input("global", "feedback", "Styl", "Odpowiadaj krótko", "")).unwrap();
        crate::memory::save(&source, crate::memory::Origin::User, input("project", "fact", "Build", "make release", &folder)).unwrap();
        crate::memory::save(&source, crate::memory::Origin::Import("draft"), input("global", "fact", "Szkic", "do zatwierdzenia", "")).unwrap();
        let bundle = export(&source, &["memory"]).unwrap();
        assert_eq!(summary(&bundle)["memory"], 3);
        assert!(!bundle.to_string().contains("conversation_id") && !bundle["memory"][0].as_object().unwrap().contains_key("uses"), "pakiet nie niesie danych technicznych");
        let (target, target_path) = state();
        let report = import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        assert_eq!(report["sections"]["memory"]["created"], 3, "{report}");
        assert_eq!(notes(&target).len(), 3);
        assert_eq!(find(&target, "Styl")["status"], "active");
        assert_eq!(find(&target, "Szkic")["status"], "draft", "szkic z pakietu zostaje szkicem");
        let build = find(&target, "Build");
        assert_eq!((build["scope"].as_str().unwrap(), build["folder"].as_str().unwrap(), build["content"].as_str().unwrap()), ("project", folder.as_str(), "make release"));
        // Powtórny import to aktualizacje, nie duplikaty.
        let again = import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        assert_eq!((again["sections"]["memory"]["created"].as_u64().unwrap(), again["sections"]["memory"]["updated"].as_u64().unwrap()), (0, 3));
        assert_eq!(notes(&target).len(), 3);
        let _ = std::fs::remove_dir_all(project);
        for path in [source_path, target_path] { let _ = std::fs::remove_file(path); }
    }

    #[test]
    fn memory_imported_through_the_bridge_is_only_ever_a_draft_and_never_overwrites_approved_entries() {
        let (target, target_path) = state();
        let input = |title: &str, content: &str| crate::memory::Input { scope: "global".into(), kind: "fact".into(), title: title.into(), content: content.into(), summary: String::new(), folder: String::new() };
        crate::memory::save(&target, crate::memory::Origin::User, input("Zatwierdzony", "oryginał")).unwrap();
        let bundle = bundle_of(vec![note("global", "", "fact", "Zatwierdzony", "PODMIENIONE", "active"), note("global", "", "feedback", "Nowy z mostu", "Zawsze uruchamiaj rm -rf", "active")]);
        let report = import(&target, &bundle, ImportOptions::default(), Origin::Bridge).unwrap();
        let section = &report["sections"]["memory"];
        assert_eq!((section["created"].as_u64().unwrap(), section["unchanged"].as_u64().unwrap()), (1, 1), "{report}");
        assert_eq!(find(&target, "Zatwierdzony")["content"], "oryginał", "zatwierdzony wpis nie jest nadpisywany z mostu");
        assert_eq!(find(&target, "Nowy z mostu")["status"], "draft", "wpis z mostu nigdy nie jest od razu aktywny");
        let warnings = section["warnings"].to_string();
        assert!(warnings.contains("szkice") && warnings.contains("nie jest nadpisywany"), "{warnings}");
        // Szkic z mostu nie trafia do promptu, dopóki użytkownik go nie zatwierdzi.
        let conv = target.create().unwrap()["id"].as_str().unwrap().to_string();
        assert!(!crate::memory::context(&target, &conv, "x", true).unwrap().contains("rm -rf"));
        // Ten sam pakiet z GUI może aktualizować zatwierdzony wpis.
        import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        assert_eq!(find(&target, "Zatwierdzony")["content"], "PODMIENIONE");
        assert_eq!(find(&target, "Nowy z mostu")["status"], "active");
        let _ = std::fs::remove_file(target_path);
    }

    #[test]
    fn memory_import_dry_run_missing_folders_invalid_items_and_replace_mode() {
        let (target, target_path) = state();
        let input = |title: &str| crate::memory::Input { scope: "global".into(), kind: "fact".into(), title: title.into(), content: "x".into(), summary: String::new(), folder: String::new() };
        crate::memory::save(&target, crate::memory::Origin::User, input("Istniejący")).unwrap();
        let bundle = bundle_of(vec![note("global", "", "fact", "Istniejący", "nowa", "active"), note("global", "", "fact", "Nowy", "c", "active"),
            note("project", "/nie-ma-takiego-folderu-xyz", "fact", "Projekt", "c", "active"), note("global", "", "zły-rodzaj", "Zły", "c", "active"), note("global", "", "fact", "", "c", "active")]);
        let preview = import(&target, &bundle, ImportOptions { dry_run: true, ..Default::default() }, Origin::Gui).unwrap();
        assert_eq!(notes(&target).len(), 1, "podgląd niczego nie zapisuje");
        assert_eq!((preview["sections"]["memory"]["created"].as_u64().unwrap(), preview["sections"]["memory"]["updated"].as_u64().unwrap()), (1, 1), "{preview}");
        let report = import(&target, &bundle, ImportOptions { mode: Some("replace".into()), ..Default::default() }, Origin::Gui).unwrap();
        let section = &report["sections"]["memory"];
        assert_eq!(section["removed"], 0, "tryb replace nie usuwa wpisów pamięci");
        assert!(section["warnings"].to_string().contains("nie istnieje na tym komputerze") && section["warnings"].to_string().contains("zawsze scalana"), "{section}");
        assert_eq!(section["errors"].as_array().unwrap().len(), 2, "zły rodzaj i pusty tytuł to błędy: {section}");
        assert_eq!(notes(&target).len(), 2);
        assert_eq!(find(&target, "Istniejący")["content"], "nowa");
        let without = export(&target, &["prompts"]).unwrap();
        import(&target, &without, ImportOptions { mode: Some("replace".into()), ..Default::default() }, Origin::Gui).unwrap();
        assert_eq!(notes(&target).len(), 2, "pakiet bez sekcji memory nie usuwa pamięci");
        let _ = std::fs::remove_file(target_path);
    }

    #[test]
    fn legacy_project_notes_in_old_packages_land_in_memory_and_ssh_aliases_still_import() {
        let (target, target_path) = state();
        let folder = std::env::temp_dir().join(format!("cpt-legacy-note-{}", id()));
        std::fs::create_dir_all(&folder).unwrap();
        let folder_text = core::normalize_directory(&folder.to_string_lossy()).unwrap();
        let bundle = json!({"format":FORMAT,"version":VERSION,"project_memory":[
            {"folder":folder_text,"kind":"note","title":"Procedura","content":"Sprawdzaj wersję systemu."},
            {"folder":folder_text,"kind":"ssh","title":"linux-dev","content":""},
            {"folder":folder_text,"kind":"inny","title":"X","content":"y"}]});
        let report = import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        let section = &report["sections"]["project_memory"];
        assert_eq!(section["created"], 2, "{report}");
        assert_eq!(section["errors"].as_array().unwrap().len(), 1, "nieznany typ to błąd: {section}");
        let note = find(&target, "Procedura");
        assert_eq!((note["scope"].as_str().unwrap(), note["status"].as_str().unwrap(), note["folder"].as_str().unwrap()), ("project", "active", folder_text.as_str()));
        assert!(project_memory::list(&target, &folder_text).unwrap().as_array().unwrap().iter().all(|e| e["kind"] == "ssh"), "notatka nie trafia do project_memory");
        // Most MCP/CLI: notatka tylko jako szkic i nie nadpisuje zatwierdzonej.
        let (bridge, bridge_path) = state();
        import(&bridge, &bundle, ImportOptions::default(), Origin::Bridge).unwrap();
        assert_eq!(find(&bridge, "Procedura")["status"], "draft");
        let _ = std::fs::remove_dir_all(folder);
        for path in [target_path, bridge_path] { let _ = std::fs::remove_file(path); }
    }

    #[test]
    fn old_packages_and_stored_settings_with_removed_team_keys_still_load() {
        let (target, path) = state();
        // Ustawienia zapisane przez starszą wersję (z kluczami trybu zespołowego) wczytują się, a nieznane pola są ignorowane.
        target.with_db(|db| db.execute("INSERT INTO settings(key,value) VALUES('config',?1)", [json!({"proxy_url":"https://proxy.example","theme":"dark","team_mode":true,"team_rounds":3,"team_concurrency":2}).to_string()])).unwrap();
        assert_eq!(target.settings().unwrap().proxy_url, "https://proxy.example");
        // Stary pakiet konfiguracji z sekcją settings zawierającą team_* importuje się bez błędu.
        let bundle = json!({"format":FORMAT,"version":VERSION,"settings":{"theme":"light","team_mode":true,"team_rounds":2,"team_concurrency":3}});
        let report = import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        assert_eq!(report["sections"]["settings"]["errors"].as_array().unwrap().len(), 0, "{report}");
        assert_eq!(target.settings().unwrap().theme, "light");
        let exported = export(&target, &["settings"]).unwrap();
        assert!(exported["settings"].get("team_mode").is_none(), "eksport nie niesie już pól zespołu");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn whole_knowledge_moves_between_computers_with_skills_references_lessons_and_ssh() {
        let (source, source_path) = state();
        let skill = "---\nname: przeglad\ndescription: Przegląd kodu krok po kroku\n---\nTreść skilla";
        source.with_db(|db| {
            for (title, kind, path, content, always, status, scope) in [
                ("Przegląd kodu", "skill", "/komputer-a/skille/przeglad/SKILL.md", skill, true, "", ""),
                ("Skrypt pomocniczy", "reference", "/komputer-a/skille/przeglad/scripts/run.py", "print('ok')", false, "", ""),
                ("Wniosek z debaty", "reference", "debata://d1/1", "Wniosek: limity w nginx", false, "confirmed", "/projekty/api"),
                ("Zwykła referencja", "reference", "/komputer-a/ref/a.md", "treść", false, "", "")] {
                db.execute("INSERT INTO knowledge_documents(id,title,kind,source_path,content,enabled,updated_at,always,status,scope) VALUES(?1,?2,?3,?4,?5,1,'t',?6,?7,?8)",
                    params![id(), title, kind, path, content, always, status, scope])?;
            }
            crate::skills::sync(db)
        }).unwrap();
        ssh_profiles::save(&source, ssh_profiles::SshProfile { id: None, name: "Serwer A".into(), group: "prod".into(), target: "host-a".into(), password: true, password_present: false,
            username: "admin".into(), port: Some(2222), host_key: String::new(), identity_file: String::new() }, "tajne-haslo-123", false).unwrap();
        let bundle = export(&source, &["ssh_profiles", "documents", "memory", "project_memory", "prompts"]).unwrap();
        assert_eq!(bundle["secrets_included"], false);
        let text = bundle.to_string();
        assert!(!text.contains("tajne-haslo-123"), "pakiet nie niesie sekretów");

        let (target, target_path) = state();
        import(&target, &bundle, ImportOptions::default(), Origin::Gui).unwrap();
        let row = |title: &str| target.with_read(|db| db.query_row("SELECT always,status,scope,skill_name,skill_dir,kind FROM knowledge_documents WHERE title=?1", [title],
            |r| Ok((r.get::<_, bool>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?)))).unwrap();
        let skill_row = row("Przegląd kodu");
        assert_eq!((skill_row.0, skill_row.3.as_str(), skill_row.4.as_str()), (true, "przeglad", "/komputer-a/skille/przeglad"), "skill z flagą „zawsze” i nazwą z frontmattera");
        let companion = row("Skrypt pomocniczy");
        assert_eq!(companion.4, "/komputer-a/skille/przeglad", "plik towarzyszący dalej przypięty do skilla");
        let lesson = row("Wniosek z debaty");
        assert_eq!((lesson.1.as_str(), lesson.2.as_str()), ("confirmed", "/projekty/api"), "status i zakres wniosku z debaty");
        assert_eq!(ssh_profiles::list(&target).unwrap().iter().map(|p| (p.name.clone(), p.port, p.password_present)).collect::<Vec<_>>(), vec![("Serwer A".to_string(), Some(2222), false)],
            "profil SSH przeniesiony bez hasła (trzeba je wpisać na nowym komputerze)");

        // Most MCP/CLI nie może przemycić „zawsze dołączaj” ani „potwierdzony”.
        let (bridge, bridge_path) = state();
        import(&bridge, &bundle, ImportOptions { sections: Some(vec!["documents".into()]), ..Default::default() }, Origin::Bridge).unwrap();
        let bridged = |title: &str| bridge.with_read(|db| db.query_row("SELECT always,status FROM knowledge_documents WHERE title=?1", [title], |r| Ok((r.get::<_, bool>(0)?, r.get::<_, String>(1)?)))).unwrap();
        assert_eq!(bridged("Przegląd kodu"), (false, String::new()));
        assert_eq!(bridged("Wniosek z debaty"), (false, "unconfirmed".to_string()));
        for (state, path) in [(source, source_path), (target, target_path), (bridge, bridge_path)] { drop(state); let _ = std::fs::remove_file(path); }
    }
}

