//! Debata dostawców AI nad efektem pracy wykonawcy w terminalu (spec: docs/superpowers/specs/2026-11-13-debata-design.md).

use crate::{openrouter::{self, Provider}, store::{id, now, AppState}};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, atomic::AtomicBool};

/// Dostawca uczestnika, moderatora albo wykonawcy (klucz jak w `conversation_provider` i `api_usage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerKind { OpenAi, OpenRouter, ClaudeCode, Proxy }

impl SpeakerKind {
    pub fn key(self) -> &'static str { match self { Self::OpenAi => "openai", Self::OpenRouter => "openrouter", Self::ClaudeCode => "claude_code", Self::Proxy => "claude" } }
    pub fn parse(value: &str) -> Option<Self> {
        match value { "openai" => Some(Self::OpenAi), "openrouter" => Some(Self::OpenRouter), "claude_code" => Some(Self::ClaudeCode), "claude" => Some(Self::Proxy), _ => None }
    }
    pub fn name(self) -> &'static str { match self { Self::OpenAi => "OpenAI", Self::OpenRouter => "OpenRouter", Self::ClaudeCode => "Claude Code", Self::Proxy => "AI Proxy" } }
    pub fn provider(self) -> Option<Provider> { match self { Self::OpenAi => Some(Provider::OpenAi), Self::OpenRouter => Some(Provider::OpenRouter), _ => None } }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub a_provider: String,
    pub a_model: String,
    pub b_provider: String,
    pub b_model: String,
    pub moderator: String,
    pub moderator_model: String,
    pub max_rounds: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: false, a_provider: "openai".into(), a_model: String::new(), b_provider: "openrouter".into(), b_model: String::new(), moderator: "none".into(), moderator_model: String::new(), max_rounds: 4 }
    }
}

pub fn settings(state: &AppState, conv: &str) -> Result<Settings, String> {
    let raw = state.with_read(|db| db.query_row("SELECT settings_json FROM conversation_debate WHERE conversation_id=?1", [conv], |r| r.get::<_, String>(0)).optional())?;
    Ok(raw.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default())
}

fn participant_ok(value: &str) -> bool { matches!(value, "openai" | "openrouter" | "claude_code") }

fn valid_model(model: &str) -> bool { model.len() <= 180 && model.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._:-".contains(&b)) }

/// Sprawdza, czy dostawca jest gotowy do pracy w debacie (klucz i model albo włączona integracja).
pub fn check_available(state: &AppState, provider: &str, model: &str) -> Result<(), String> {
    let kind = SpeakerKind::parse(provider).ok_or("Nieznany dostawca debaty.")?;
    match kind.provider() {
        Some(p) => {
            let config = openrouter::config(state, p)?;
            let has_model = !model.is_empty() || config["model"].as_str().is_some_and(|m| !m.is_empty());
            if !config["token_present"].as_bool().unwrap_or(false) || !has_model { return Err(format!("Zapisz klucz i model w sekcji {}.", p.name())); }
            Ok(())
        }
        None if kind == SpeakerKind::ClaudeCode => {
            if !crate::claude_code::config(state)?.enabled { return Err("Włącz integrację Claude Code w ustawieniach, aby użyć jej w debacie.".into()); }
            Ok(())
        }
        None => Err("AI Proxy nie może być uczestnikiem debaty.".into()),
    }
}

fn normalize(mut s: Settings) -> Result<Settings, String> {
    for model in [&mut s.a_model, &mut s.b_model, &mut s.moderator_model] { *model = model.trim().to_string(); }
    if !participant_ok(&s.a_provider) || !participant_ok(&s.b_provider) { return Err("Uczestnik debaty: OpenAI, OpenRouter albo Claude Code.".into()); }
    if !matches!(s.moderator.as_str(), "none" | "claude_code" | "openai" | "openrouter") { return Err("Moderator debaty: wyłączony, Claude Code, OpenAI albo OpenRouter.".into()); }
    if !(1..=4).contains(&s.max_rounds) { return Err("Liczba rund debaty: od 1 do 4.".into()); }
    if ![&s.a_model, &s.b_model, &s.moderator_model].iter().all(|m| valid_model(m)) { return Err("Nieprawidłowy identyfikator modelu w ustawieniach debaty.".into()); }
    if s.a_provider == "claude_code" { s.a_model.clear(); }
    if s.b_provider == "claude_code" { s.b_model.clear(); }
    if matches!(s.moderator.as_str(), "none" | "claude_code") { s.moderator_model.clear(); }
    Ok(s)
}

/// Pełna walidacja ustawień: format oraz gotowość dostawców (klucze, integracja Claude Code).
pub fn validate(state: &AppState, s: Settings) -> Result<Settings, String> {
    let s = normalize(s)?;
    check_available(state, &s.a_provider, &s.a_model)?;
    check_available(state, &s.b_provider, &s.b_model)?;
    if s.moderator != "none" { check_available(state, &s.moderator, &s.moderator_model)?; }
    Ok(s)
}

pub fn save_settings(state: &AppState, conv: &str, s: Settings) -> Result<Settings, String> {
    let s = validate(state, s)?;
    let raw = serde_json::to_string(&s).map_err(|e| e.to_string())?;
    state.with_db(|db| db.execute("INSERT INTO conversation_debate(conversation_id,settings_json) VALUES(?1,?2) ON CONFLICT(conversation_id) DO UPDATE SET settings_json=excluded.settings_json", params![conv, raw]))?;
    let _ = state.log("info", "debate", "settings", "success", Some(conv), json!({"enabled": s.enabled, "a": s.a_provider, "b": s.b_provider, "moderator": s.moderator, "max_rounds": s.max_rounds}), "Zapisano ustawienia debaty");
    state.changed();
    Ok(s)
}

/// Ostrzeżenie (bez blokady): ten sam dostawca po obu stronach albo uczestnik oceniający własną pracę.
pub fn warning(s: &Settings, executor: &str) -> Option<String> {
    let mut notes = Vec::new();
    if s.a_provider == s.b_provider { notes.push("Uczestnicy A i B to ten sam dostawca — debata może być mało krytyczna.".to_string()); }
    for (label, provider) in [("A", &s.a_provider), ("B", &s.b_provider)] {
        if provider == executor { notes.push(format!("Uczestnik {label} to ten sam dostawca co wykonawca — ocenia własną pracę.")); }
    }
    (!notes.is_empty()).then(|| notes.join(" "))
}

/// Limit tokenów odpowiedzi w debacie (z zapasem na rozumowanie modeli typu GLM/o-series).
pub(crate) const MAX_OUTPUT: usize = 16384;

/// Wywołanie mówcy debaty: uczestnika, moderatora albo autora wyniku.
#[derive(Debug, Clone)]
pub enum Speaker { Provider(Provider, Option<String>), Proxy, ClaudeCode }

impl Speaker {
    pub fn from_kind(kind: SpeakerKind, model: &str) -> Self {
        let model = Some(model.trim().to_string()).filter(|m| !m.is_empty());
        match kind { SpeakerKind::OpenAi => Self::Provider(Provider::OpenAi, model), SpeakerKind::OpenRouter => Self::Provider(Provider::OpenRouter, model), SpeakerKind::ClaudeCode => Self::ClaudeCode, SpeakerKind::Proxy => Self::Proxy }
    }
    pub fn kind(&self) -> SpeakerKind {
        match self { Self::Provider(Provider::OpenAi, _) => SpeakerKind::OpenAi, Self::Provider(Provider::OpenRouter, _) => SpeakerKind::OpenRouter, Self::Proxy => SpeakerKind::Proxy, Self::ClaudeCode => SpeakerKind::ClaudeCode }
    }
    pub fn model(&self) -> Option<&str> { match self { Self::Provider(_, m) => m.as_deref(), _ => None } }
    /// Tekst odpowiedzi i koszt (jeśli dostawca go podaje).
    pub async fn ask(&self, state: &Arc<AppState>, conv: &str, purpose: &str, cancel: Arc<AtomicBool>, system: &str, prompt: &str) -> Result<(String, Option<f64>), String> {
        if matches!(self,Self::Provider(..)) || !purpose.contains("debate") {return self.ask_once(state,conv,purpose,cancel,system,prompt).await;}
        let system=format!("{system}\n{}",crate::library::COMPAT_NOTE);
        let mut session=crate::library::ReadSession::start(&state,conv)?;let mut cost=Some(0.0);
        let _=state.log("info","knowledge","library_transport","compatibility",Some(conv),json!({"provider":self.kind().key(),"purpose":purpose}),"Biblioteka: jawny tryb zgodności tekstowej");
        let deadline=tokio::time::Instant::now()+crate::reliability::remaining(crate::reliability::turn_timeout(state));
        loop {
            session.check(state,conv)?;
            if cancel.load(std::sync::atomic::Ordering::SeqCst) {return Err("Anulowano odczyt biblioteki".into());}
            let prompt=format!("{prompt}\n{}",session.transcript);
            if tokio::time::Instant::now()>=deadline {return Err("[TASK_TIMEOUT] Wyczerpano wspólny czas odpowiedzi uczestnika debaty".into());}
            let (text,next)=crate::reliability::TURN_DEADLINE.scope(deadline,self.ask_once(state,conv,purpose,cancel.clone(),&system,&prompt)).await?;
            cost=cost.zip(next).map(|(a,b)|a+b);
            if let Some(text)=session.consume(state,conv,self.kind().key(),&text)? {return Ok((text,cost));}
        }
    }
    async fn ask_once(&self, state: &Arc<AppState>, conv: &str, purpose: &str, cancel: Arc<AtomicBool>, system: &str, prompt: &str) -> Result<(String, Option<f64>), String> {
        match self {
            Self::Provider(provider, model) => {
                let raised = openrouter::ask_text_as(state,conv,*provider,cancel.clone(),openrouter::TextRequest{model:model.as_deref(),purpose,max_output:Some(MAX_OUTPUT),system,prompt}).await;
                // Model z mniejszym limitem odpowiedzi (np. inny model w OpenRouterze) odrzuca podniesiony limit: ponów z limitem z ustawień rozmowy.
                match raised {
                    Err(e) if e.contains("HTTP 400") => openrouter::ask_text_as(state,conv,*provider,cancel,openrouter::TextRequest{model:model.as_deref(),purpose,max_output:None,system,prompt}).await,
                    other => other,
                }
            }
            Self::ClaudeCode => crate::claude_code::ask_plain(state.clone(), conv, purpose, system, prompt, cancel).await,
            Self::Proxy => {
                let data = crate::core::request(state, "/ask", json!({"prompt": prompt, "system": system, "tools": [], "max_turns": 1, "timeout_ms": 120000, "label": "Quaestor-debate"}), Some(conv), cancel, purpose, None).await?;
                let text = data["text"].as_str().filter(|t| !t.trim().is_empty()).ok_or("AI Proxy nie zwrócił tekstu.")?.to_string();
                Ok((text, data["cost_usd"].as_f64()))
            }
        }
    }
}

// ---------- Materiał startowy, stanowiska i zgoda ----------

fn cut(text: &str, limit: usize) -> String { crate::claude_code_live::cut(text, limit) }

/// Opis udostępnionej sesji terminala rozmowy (albo jej braku) dla uczestników.
pub fn session_note(state: &AppState, conv: &str) -> (bool, String) {
    match state.ssh_terminal.shared_kind(conv) {
        // Bez adresu sesji (login@host): agent pracuje w zalogowanej sesji i go nie potrzebuje.
        Some(kind) => (true, format!("Udostępniona sesja terminala: {} ({}), składnia {}.", if kind.local { "lokalna" } else { "SSH" }, if kind.local { kind.label.as_str() } else { "zdalny serwer" },
            match kind.shell { crate::ssh_protocol::Shell::Posix => "POSIX (sh/bash)", crate::ssh_protocol::Shell::PowerShell => "PowerShell" })),
        None => (false, "Brak udostępnionej sesji terminala — brak udostępnionej sesji, odczyty niedostępne.".into()),
    }
}

/// Materiał do oceny: zadanie użytkownika, transkrypt tury wykonawcy (karty i wypowiedzi), odpowiedź końcowa, rodzaj sesji.
pub fn material(state: &AppState, conv: &str, source_message_id: &str) -> Result<String, String> {
    struct Row { role: String, content: String, provider: String, kind: Option<String>, script: String, explanation: String, status: String, code: Option<i64>, stdout: String, stderr: String }
    let (task, rows) = state.with_read(|db| {
        let source: i64 = db.query_row("SELECT rowid FROM messages WHERE id=?1 AND conversation_id=?2", params![source_message_id, conv], |r| r.get(0))?;
        let user: Option<(i64, String)> = db.query_row("SELECT rowid,content FROM messages WHERE conversation_id=?1 AND role='user' AND rowid<?2 ORDER BY rowid DESC LIMIT 1", params![conv, source], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let start = user.as_ref().map(|u| u.0).unwrap_or(0);
        let mut stmt = db.prepare("SELECT m.role,m.content,coalesce(mp.provider,cp.provider,'claude'),t.kind,coalesce(t.script,''),coalesce(t.explanation,''),coalesce(t.status,''),t.exit_code,coalesce(t.stdout,''),coalesce(t.stderr,'')
            FROM messages m LEFT JOIN message_provider mp ON mp.message_id=m.id LEFT JOIN conversation_provider cp ON cp.conversation_id=m.conversation_id LEFT JOIN tool_runs t ON t.message_id=m.id
            WHERE m.conversation_id=?1 AND m.rowid>?2 AND m.rowid<=?3 ORDER BY m.rowid")?;
        let rows = stmt.query_map(params![conv, start, source], |r| Ok(Row { role: r.get(0)?, content: r.get(1)?, provider: r.get(2)?, kind: r.get(3)?, script: r.get(4)?, explanation: r.get(5)?, status: r.get(6)?, code: r.get(7)?, stdout: r.get(8)?, stderr: r.get(9)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((user.map(|u| u.1).unwrap_or_default(), rows))
    }).map_err(|e| if e.contains("no rows") || e.contains("Query returned no rows") { "Nie znaleziono odpowiedzi do oceny.".to_string() } else { e })?;
    let mut out = format!("## Zadanie użytkownika\n{}\n\n## Przebieg pracy wykonawcy\n", cut(&task, 4000));
    let mut step = 0;
    let last = rows.len().saturating_sub(1);
    for (index, row) in rows.iter().enumerate() {
        match row.kind.as_deref() {
            Some("debate_read") => continue,
            Some(kind) => {
                step += 1;
                let (label, command) = if kind == "claude_code_tool" {
                    let raw: Value = serde_json::from_str(&row.script).unwrap_or(Value::Null);
                    let name = raw["tool_name"].as_str().unwrap_or("narzędzie");
                    let short = name.rsplit("__").next().unwrap_or(name);
                    let summary = crate::claude_code_live::tool_summary(short, &raw["input"]);
                    (format!("Claude Code · {short}"), cut(if summary.trim().is_empty() { raw["input"].to_string() } else { summary }.trim(), 600))
                } else { (kind.to_string(), cut(&row.script, 1000)) };
                out.push_str(&format!("\n### Krok {step}: {label}\nOpis: {}\nPolecenie: {}\nStatus: {}{}\n", cut(&row.explanation, 300), command, row.status,
                    row.code.map(|c| format!(", kod wyjścia: {c}")).unwrap_or_default()));
                if !row.stdout.trim().is_empty() { out.push_str(&format!("stdout:\n{}\n", cut(&row.stdout, 1200))); }
                if !row.stderr.trim().is_empty() { out.push_str(&format!("stderr:\n{}\n", cut(&row.stderr, 400))); }
            }
            None if index != last && row.role == "assistant" && row.provider == "claude_code" => {
                out.push_str(&format!("\nWypowiedź wykonawcy: {}\n", cut(&row.content, 1500)));
            }
            None => {}
        }
    }
    if step == 0 { out.push_str("(brak działań w terminalu)\n"); }
    let final_answer = rows.last().map(|r| r.content.as_str()).unwrap_or("");
    out.push_str(&format!("\n## Odpowiedź końcowa wykonawcy\n{}\n\n## Sesja terminala\n{}\n", cut(final_answer, 4000), session_note(state, conv).1));
    // Skille i referencje użytkownika pasujące do zadania: metodyka i dane dla uczestników, moderatora i autora wyniku.
    let knowledge = crate::knowledge::for_turn_tools(state, conv, &task, "debate",true)?;
    if !knowledge.is_empty() { out.push_str(&format!("\n## Materiały użytkownika (skille i referencje)\n{knowledge}\n")); }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision { Accept(String), Propose, NeedRead(String, String) }

#[derive(Debug, Clone)]
pub struct Stance { pub decision: Decision, pub assessment: String, pub fixes: Vec<String>, pub objections: Vec<String>, pub confidence: f64,
    /// Wszystkie prośby o odczyt (polecenie, cel); pierwsza jest też w `Decision::NeedRead`.
    pub reads: Vec<(String, String)> }

pub fn version_id(speaker: char, round: u8) -> String { format!("{speaker}{round}") }

/// Wyciąga obiekt JSON z odpowiedzi (także z bloku ```json).
pub fn extract_json(text: &str) -> Result<Value, String> {
    // Najpierw cały obiekt od pierwszego `{` do ostatniego `}`: wartości (np. prompt) mogą zawierać ``` w środku.
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) {
        if let Ok(value) = serde_json::from_str::<Value>(&text[start..=end]) { if value.is_object() { return Ok(value); } }
    }
    let body = text.find("```").and_then(|start| {
        let rest = &text[start + 3..];
        let rest = rest.strip_prefix("json").unwrap_or(rest);
        rest.find("```").map(|end| rest[..end].to_string())
    }).unwrap_or_else(|| text.to_string());
    let (start, end) = (body.find('{').ok_or("brak obiektu JSON")?, body.rfind('}').ok_or("brak obiektu JSON")?);
    if end < start { return Err("brak obiektu JSON".into()); }
    let value: Value = serde_json::from_str(&body[start..=end]).map_err(|e| format!("nieprawidłowy JSON: {e}"))?;
    if !value.is_object() { return Err("odpowiedź nie jest obiektem JSON".into()); }
    Ok(value)
}

fn fold(text: &str) -> String {
    text.trim().to_lowercase().chars().map(|c| match c { 'ą' => 'a', 'ć' => 'c', 'ę' => 'e', 'ł' => 'l', 'ń' => 'n', 'ó' => 'o', 'ś' => 's', 'ź' | 'ż' => 'z', other => other }).collect()
}

fn field<'a>(value: &'a Value, names: &[&str]) -> &'a Value {
    names.iter().map(|n| &value[*n]).find(|v| !v.is_null()).unwrap_or(&Value::Null)
}

fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items.iter().filter_map(|i| i.as_str().map(|s| s.trim().to_string()).or_else(|| (!i.is_null()).then(|| i.to_string()))).filter(|s| !s.is_empty()).take(30).collect(),
        Value::String(s) if !s.trim().is_empty() => vec![s.trim().to_string()],
        _ => Vec::new(),
    }
}

/// Stanowisko uczestnika (spec §3). Akceptacja wersji spoza `known_versions` jest błędem formatu (bez fałszywej zgody).
pub fn parse_stance(text: &str, known_versions: &[String]) -> Result<Stance, String> {
    let value = extract_json(text)?;
    let decision_raw = fold(field(&value, &["decyzja", "decision"]).as_str().ok_or("brak pola „decyzja”")?);
    let assessment = field(&value, &["ocena", "assessment"]).as_str().unwrap_or("").trim().to_string();
    let read = field(&value, &["odczyt", "read"]);
    let reads: Vec<(String, String)> = match read { Value::Array(items) => items.iter().collect(), other => vec![other] }.into_iter()
        .filter_map(|r| field(r, &["polecenie", "command"]).as_str().map(str::trim).filter(|c| !c.is_empty()).map(|c| (c.to_string(), field(r, &["cel", "purpose"]).as_str().unwrap_or("").trim().to_string())))
        .take(10).collect();
    let decision = if decision_raw.starts_with("akceptuj") {
        let version = field(&value, &["akceptowana_wersja", "accepted_version"]).as_str().map(|v| v.trim().to_uppercase()).filter(|v| !v.is_empty())
            .ok_or("decyzja „akceptuję” wymaga pola „akceptowana_wersja”")?;
        if !known_versions.contains(&version) { return Err(format!("nieznana wersja „{version}” (znane: {})", if known_versions.is_empty() { "brak".into() } else { known_versions.join(", ") })); }
        Decision::Accept(version)
    } else if decision_raw.starts_with("proponuj") {
        Decision::Propose
    } else if decision_raw.starts_with("potrzebuj") {
        let first = reads.first().cloned().ok_or("decyzja „potrzebuję odczytu” wymaga pola „odczyt.polecenie”")?;
        Decision::NeedRead(first.0, first.1)
    } else {
        return Err(format!("nieznana decyzja „{decision_raw}”"));
    };
    if assessment.is_empty() && decision == Decision::Propose { return Err("brak pola „ocena”".into()); }
    let confidence = field(&value, &["pewność", "pewnosc", "confidence"]).as_f64().unwrap_or(0.5).clamp(0.0, 1.0);
    let reads = if matches!(decision, Decision::NeedRead(..)) { reads } else { Vec::new() };
    Ok(Stance { decision, assessment: cut(&assessment, 6000), fixes: strings(field(&value, &["poprawki", "fixes"])), objections: strings(field(&value, &["zastrzeżenia", "zastrzezenia", "objections"])), confidence, reads })
}

/// Zgoda: obaj akceptują tę samą wersję.
pub fn agreed(a: &Stance, b: &Stance) -> Option<String> {
    match (&a.decision, &b.decision) { (Decision::Accept(x), Decision::Accept(y)) if x == y => Some(x.clone()), _ => None }
}

pub const STANCE_FORMAT: &str = r#"Odpowiedz WYŁĄCZNIE jednym obiektem JSON (bez tekstu przed i po):
{
  "decyzja": "akceptuję | proponuję | potrzebuję odczytu",
  "akceptowana_wersja": "identyfikator wersji, np. B1 (tylko przy „akceptuję”)",
  "ocena": "ocena efektu pracy wykonawcy: co zrobiono dobrze, co źle, czy cel osiągnięto",
  "poprawki": ["konkretny krok poprawki 1", "krok 2"],
  "zastrzeżenia": ["wątpliwość, której nie da się rozstrzygnąć"],
  "odczyt": {"polecenie": "jedna linia, tylko odczyt stanu", "cel": "co chcesz sprawdzić"},
  "pewność": 0.0-1.0
}
Zwięźle: ocena do 800 znaków, najwyżej 5 poprawek po 200 znaków, bez powtarzania materiału.
Zasady: „proponuję” = Twoja wersja oceny i listy poprawek (aplikacja nada jej identyfikator, np. A0, B1). „akceptuję” = zgadzasz się z istniejącą wersją (swoją albo drugiego uczestnika) i podajesz jej identyfikator. „potrzebuję odczytu” = chcesz sprawdzić stan systemu jednym poleceniem; możesz dodać ocenę roboczą."#;

pub fn participant_system(label: &str, round: u8, reads_available: bool) -> String {
    let stage = if round == 0 {
        "To runda 0: przygotuj niezależną ocenę, bez wglądu w opinię drugiego uczestnika.".to_string()
    } else {
        format!("To runda {round}: odnieś się do stanowiska drugiego uczestnika. Jeśli jego wersja jest trafna, zaakceptuj ją; jeśli nie, zaproponuj nową wersję łączącą trafne elementy obu stanowisk i uzasadnij różnice. Nie podtrzymuj w kółko własnej wersji — jeśli obaj uczestnicy dwa razy z rzędu akceptują swoje wersje, debata kończy się impasem.")
    };
    let reads = if reads_available {
        "Odczyty: możesz poprosić o najwyżej 2 polecenia na rundę w udostępnionym terminalu. Wyłącznie polecenia, które NIE zmieniają stanu systemu, jedna linia. Każde polecenie zatwierdza użytkownik; wynik zobaczą obaj uczestnicy w następnej rundzie."
    } else {
        "Brak udostępnionej sesji terminala — odczyty niedostępne. Oceniaj na podstawie transkryptu."
    };
    format!("Jesteś uczestnikiem debaty ({label}) oceniającym efekt pracy agenta wykonawcy w terminalu. Oceniasz na podstawie faktycznych wyników poleceń, nie deklaracji wykonawcy. Odpowiadasz po polsku.\n{stage}\n{reads}\n\n{STANCE_FORMAT}")
}

// ---------- Moderator ----------

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict { Continue, Finish, FalseAgreement }

impl Verdict { fn key(&self) -> &'static str { match self { Self::Continue => "dalej", Self::Finish => "koniec", Self::FalseAgreement => "pozorna_zgoda" } } }

/// Werdykt moderatora (spec §5): werdykt, uzasadnienie, uwagi dla uczestników.
pub fn parse_verdict(text: &str) -> Result<(Verdict, String, String), String> {
    let value = extract_json(text)?;
    let raw = fold(field(&value, &["werdykt", "verdict"]).as_str().ok_or("brak pola „werdykt”")?).replace(' ', "_");
    let verdict = match raw.as_str() { "dalej" => Verdict::Continue, "koniec" => Verdict::Finish, "pozorna_zgoda" => Verdict::FalseAgreement, other => return Err(format!("nieznany werdykt „{other}”")) };
    let reason = field(&value, &["uzasadnienie", "reason"]).as_str().unwrap_or("").trim().to_string();
    let remarks = field(&value, &["uwagi_dla_uczestników", "uwagi_dla_uczestnikow", "uwagi", "notes"]).as_str().unwrap_or("").trim().to_string();
    Ok((verdict, reason, remarks))
}

pub(crate) const MODERATOR_SYSTEM: &str = r#"Jesteś moderatorem debaty dwóch uczestników (A i B), którzy oceniają efekt pracy agenta w terminalu. Odpowiadasz po polsku. Pilnujesz, żeby zgoda wynikała z argumentów i faktów z wyników poleceń, a nie z uprzejmości.
Po każdej rundzie wybierz werdykt:
- "dalej" — kolejna runda ma sens;
- "koniec" — dalsza wymiana nic nie wniesie (impas albo wynik wystarczający);
- "pozorna_zgoda" — uczestnicy zaakceptowali tę samą wersję, ale zgoda nie wynika z argumentów albo pomija istotne zastrzeżenia.
W polu uwag wskaż uczestnikom, co jeszcze trzeba rozstrzygnąć.
Odpowiedz WYŁĄCZNIE obiektem JSON: {"werdykt": "dalej | koniec | pozorna_zgoda", "uzasadnienie": "…", "uwagi_dla_uczestników": "…"}"#;

/// Moderator Claude Code jest niedostępny, gdy integracja jest wyłączona albo nie ma programu `claude`.
fn claude_code_unavailable(state: &AppState) -> bool {
    match crate::claude_code::config(state) { Ok(c) => !c.enabled || crate::claude_code::resolve_binary(&c).is_err(), Err(_) => true }
}

pub(crate) const MODERATOR_MISSING: &str = "Moderator Claude Code niedostępny — debata bez moderatora.";

// ---------- Odczyty stanu (karty debate_read) ----------

pub(crate) const MAX_READS: usize = 2;
const READ_LIMIT: usize = 8 * 1024;

/// Karta zgody na odczyt w udostępnionej sesji. `None`, gdy rozmowa nie ma udostępnionej sesji terminala.
fn stage_read(state: &AppState, conv: &str, debate: &str, speaker: char, provider_label: &str, command: &str, purpose: &str) -> Result<Option<String>, String> {
    if state.ssh_terminal.grant(conv).is_none() { return Ok(None); }
    let (message, card, time) = (id(), id(), now());
    let label = format!("Debata · odczyt ({provider_label})");
    let explanation = crate::store::redact(&format!("Uczestnik debaty {speaker} ({provider_label}): {}. Polecenie zaproponowane przez uczestnika debaty.", if purpose.is_empty() { "odczyt stanu" } else { purpose }));
    let command = crate::store::redact(command);
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        let step: i64 = tx.query_row("SELECT count(*)+1 FROM tool_runs WHERE conversation_id=?1 AND kind='debate_read'", [conv], |r| r.get(0))?;
        tx.execute("INSERT INTO messages(id,conversation_id,role,content,status,created_at) VALUES(?1,?2,'assistant',?3,'success',?4)", params![message, conv, label, time])?;
        tx.execute("INSERT INTO message_provider(message_id,provider,model) VALUES(?1,'debate',NULL)", [&message])?;
        tx.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,kind,external_id) VALUES(?1,?2,?3,?4,?5,'','pending_approval',?6,?7,'debate_read',?8)",
            params![card, message, conv, explanation, command, step, time, debate])?;
        tx.commit()
    })?;
    let _ = state.log("info", "debate", "read", "pending_approval", Some(conv), json!({"debate_id": debate, "tool_run_id": card, "speaker": speaker.to_string()}), "Uczestnik debaty prosi o odczyt");
    state.changed();
    Ok(Some(card))
}

fn limit_bytes(text: &str, limit: usize) -> String {
    if text.len() <= limit { return text.to_string(); }
    let cut = text.char_indices().map(|(i, _)| i).take_while(|i| *i <= limit).last().unwrap_or(0);
    format!("{}\n[wynik skrócony do {} KB]", &text[..cut], limit / 1024)
}

/// Czeka na decyzję użytkownika i wynik karty; zwraca tekst dla uczestników.
async fn wait_read(state: &AppState, card: &str, cancel: &AtomicBool, debate: &str) -> String {
    loop {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) || !is_running(state, debate) {
            let _ = state.with_db(|db| db.execute("UPDATE tool_runs SET status='cancelled' WHERE id=?1 AND status='pending_approval'", [card]));
            return "odczyt anulowany".into();
        }
        let row = state.with_read(|db| db.query_row("SELECT status,stdout,stderr,exit_code FROM tool_runs WHERE id=?1", [card], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<i32>>(3)?))));
        match row {
            Ok((status, stdout, stderr, code)) => match status.as_str() {
                "pending_approval" | "running" => {}
                "rejected" => return "odczyt odrzucony przez użytkownika".into(),
                "cancelled" | "interrupted" => return "odczyt anulowany".into(),
                _ => {
                    let mut out = format!("status: {status}{}\n", code.map(|c| format!(", kod wyjścia: {c}")).unwrap_or_default());
                    if !stdout.trim().is_empty() { out.push_str(&format!("stdout:\n{stdout}\n")); }
                    if !stderr.trim().is_empty() { out.push_str(&format!("stderr:\n{stderr}\n")); }
                    return limit_bytes(&out, READ_LIMIT);
                }
            },
            Err(e) => return format!("błąd odczytu karty: {e}"),
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

/// Rozmowa karty odczytu debaty albo `None`, gdy karta nie jest `debate_read`.
pub fn read_card(state: &AppState, tool_run_id: &str) -> Result<Option<String>, String> {
    state.with_read(|db| db.query_row("SELECT conversation_id FROM tool_runs WHERE id=?1 AND kind='debate_read'", [tool_run_id], |r| r.get(0)).optional())
}

/// Wykonanie zatwierdzonej karty odczytu (z `core::approve`).
pub async fn execute_read(state: Arc<AppState>, tool_run_id: &str) -> Result<(), String> {
    let (conv, script, status, debate): (String, String, String, Option<String>) = state.with_db(|db| db.query_row("SELECT conversation_id,script,status,external_id FROM tool_runs WHERE id=?1 AND kind='debate_read'", [tool_run_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))))?;
    if status != "pending_approval" { return Err(if status == "cancelled" { "Odczyt został anulowany (debata zatrzymana).".into() } else { "Ten odczyt został już rozpatrzony.".into() }); }
    if !debate.as_deref().is_some_and(|d| is_running(&state, d)) {
        state.with_db(|db| db.execute("UPDATE tool_runs SET status='cancelled' WHERE id=?1 AND status='pending_approval'", [tool_run_id]))?;
        state.changed();
        return Err("Debata, która zleciła odczyt, już się zakończyła.".into());
    }
    let Some(grant) = state.ssh_terminal.grant(&conv) else {
        state.with_db(|db| db.execute("UPDATE tool_runs SET status='error',stderr='Sesja terminala nie jest już udostępniona.' WHERE id=?1 AND status='pending_approval'", [tool_run_id]))?;
        let _ = state.log("warning", "debate", "read", "error", Some(&conv), json!({"tool_run_id": tool_run_id}), "Odczyt debaty bez udostępnionej sesji");
        state.changed();
        return Ok(());
    };
    // Atomowo z sprawdzeniem debaty: zatrzymanie między kontrolą a startem nie dopuści do wykonania.
    if state.with_db(|db| db.execute("UPDATE tool_runs SET status='running' WHERE id=?1 AND status='pending_approval' AND EXISTS(SELECT 1 FROM debates d WHERE d.id=tool_runs.external_id AND d.status='running')", [tool_run_id]))? != 1 {
        return Err("Odczyt nie może się już wykonać (debata zatrzymana albo karta rozpatrzona).".into());
    }
    state.changed();
    let timeout = state.settings().map(|s| s.timeout_seconds).unwrap_or(60);
    let cancel = Arc::new(AtomicBool::new(false));
    let started = std::time::Instant::now();
    let result = state.ssh_terminal.run(&conv, &grant, &script, timeout, cancel).await;
    let redact = crate::store::redact;
    match result {
        Ok(output) => state.with_db(|db| db.execute("UPDATE tool_runs SET status=?2,stdout=?3,stderr=?4,exit_code=?5 WHERE id=?1", params![tool_run_id, output.status, redact(&output.stdout), redact(&output.stderr), output.exit_code]))?,
        Err(e) => state.with_db(|db| db.execute("UPDATE tool_runs SET status='error',stderr=?2 WHERE id=?1", params![tool_run_id, redact(&e)]))?,
    };
    let _ = state.log("info", "debate", "read", "finished", Some(&conv), json!({"tool_run_id": tool_run_id, "duration_ms": started.elapsed().as_millis() as u64}), "Wykonano odczyt debaty");
    state.changed();
    Ok(())
}

/// Odrzucenie karty odczytu przez użytkownika.
pub fn reject_read(state: &AppState, tool_run_id: &str) -> Result<(), String> {
    let n = state.with_db(|db| db.execute("UPDATE tool_runs SET status='rejected' WHERE id=?1 AND kind='debate_read' AND status='pending_approval'", [tool_run_id]))?;
    if n != 1 { return Err("Odczyt nie oczekuje na zgodę.".into()); }
    state.changed();
    Ok(())
}

// ---------- Silnik debaty ----------

/// Szereguje start debat (sprawdzenie „najwyżej jedna debata w rozmowie” i zapis).
static START: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn active(state: &AppState, conv: &str) -> Result<Option<String>, String> {
    state.with_read(|db| db.query_row("SELECT id FROM debates WHERE conversation_id=?1 AND status IN ('running','finishing','stopping') ORDER BY created_at DESC LIMIT 1", [conv], |r| r.get(0)).optional())
}

fn is_running(state: &AppState, debate: &str) -> bool {
    state.with_read(|db| db.query_row("SELECT status FROM debates WHERE id=?1", [debate], |r| r.get::<_, String>(0))).map(|s| s == "running").unwrap_or(false)
}

/// Przy starcie aplikacji: przerwane debaty i ich oczekujące karty odczytu.
pub fn recover(state: &AppState) -> Result<(), String> {
    state.with_db(|db| {
        db.execute("UPDATE debates SET status='interrupted',error='Aplikacja została zamknięta w trakcie debaty.',updated_at=?1 WHERE status IN ('running','finishing','stopping')", [now()])?;
        db.execute("UPDATE tool_runs SET status='cancelled' WHERE kind='debate_read' AND status IN ('pending_approval','running')", [])?;
        Ok(())
    })
}

#[derive(Clone)]
pub(crate) struct Party { pub tag: char, pub speaker: Speaker, pub name: String }

fn party(tag: char, provider: &str, model: &str) -> Party {
    let kind = SpeakerKind::parse(provider).unwrap_or(SpeakerKind::OpenAi);
    let speaker = Speaker::from_kind(kind, model);
    let name = match speaker.model() { Some(m) => format!("{} · {m}", kind.name()), None => kind.name().to_string() };
    Party { tag, speaker, name }
}

/// Autor wyniku bez moderatora: wykonawca, czyli dostawca rozmowy.
fn executor_speaker(state: &AppState, conv: &str) -> Result<Speaker, String> {
    let mut provider = state.provider(conv)?;
    // Codex jest wykonawcą lokalnym. Podsumowanie debaty bez moderatora pisze uczestnik A;
    // nie uruchamiamy agenta z narzędziami do zadania wymagającego wyłącznie odpowiedzi tekstowej.
    if provider=="codex" {let s=settings(state,conv)?;return Ok(party('A',&s.a_provider,&s.a_model).speaker);}
    // Jak w `core::send_turn`: rozmowa „AI Proxy” przy wyłączonym Proxy pracuje na dostawcy zastępczym.
    if provider == "claude" && !state.proxy_enabled()? { provider = openrouter::alternative(state)?.key().to_string(); }
    Ok(Speaker::from_kind(SpeakerKind::parse(&provider).unwrap_or(SpeakerKind::Proxy), ""))
}

pub fn start(state: Arc<AppState>, conv: &str, source_message_id: &str) -> Result<String, String> {
    let settings = normalize(settings(&state, conv)?)?;
    check_available(&state, &settings.a_provider, &settings.a_model)?;
    check_available(&state, &settings.b_provider, &settings.b_model)?;
    if (settings.a_provider == "claude_code" || settings.b_provider == "claude_code") && claude_code_unavailable(&state) {
        return Err("Claude Code jest niedostępny (integracja wyłączona albo brak programu claude) — debata z jego udziałem nie wystartuje.".into());
    }
    let mut settings = settings;
    let mut notes = Vec::new();
    if settings.moderator == "claude_code" && claude_code_unavailable(&state) {
        settings.moderator = "none".into();
        notes.push(MODERATOR_MISSING.to_string());
    } else if settings.moderator != "none" {
        check_available(&state, &settings.moderator, &settings.moderator_model)?;
    }
    let _gate = START.lock().map_err(|_| "Blokada debaty")?;
    if active(&state, conv)?.is_some() { return Err("W tej rozmowie trwa już debata.".into()); }
    let role: Option<String> = state.with_read(|db| db.query_row("SELECT role FROM messages WHERE id=?1 AND conversation_id=?2", params![source_message_id, conv], |r| r.get(0)).optional())?;
    if role.as_deref() != Some("assistant") { return Err("Debata wymaga odpowiedzi asystenta do oceny.".into()); }
    let (debate, task, time) = (id(), id(), now());
    let title = format!("Debata · {} vs {}", party('A', &settings.a_provider, &settings.a_model).name, party('B', &settings.b_provider, &settings.b_model).name);
    let raw = serde_json::to_string(&settings).map_err(|e| e.to_string())?;
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        tx.execute("INSERT INTO runtime_tasks(id,parent_task_id,conversation_id,mode,title,prompt,status,depth,created_at,updated_at,agent) VALUES(?1,NULL,?2,'debate',?3,'','running',0,?4,?4,'debate')", params![task, conv, title, time])?;
        tx.execute("INSERT INTO debates(id,conversation_id,source_message_id,task_id,settings_json,status,rounds,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,'running',0,?6,?6)", params![debate, conv, source_message_id, task, raw, time])?;
        tx.commit()
    })?;
    for note in &notes { save_turn(&state, &debate, &Turn { round: 0, speaker: "note", provider: "app", payload: note, ..Turn::default() })?; }
    let cancel = Arc::new(AtomicBool::new(false));
    crate::task_runtime::register_handle(&state, &task, cancel.clone())?;
    let _ = crate::task_events::publish(&state, &task, Some(conv), "task.started", "running", json!({"mode": "debate", "debate_id": debate}));
    let _ = state.log("info", "debate", "start", "success", Some(conv), json!({"debate_id": debate, "a": settings.a_provider, "b": settings.b_provider, "moderator": settings.moderator, "max_rounds": settings.max_rounds}), "Rozpoczęto debatę");
    state.emit("debate_changed", json!({"conversation_id": conv, "debate_id": debate}));
    state.changed();
    let (st, d) = (state.clone(), debate.clone());
    tauri::async_runtime::spawn(async move { run(st, d, settings, cancel).await; });
    Ok(debate)
}

/// Zatrzymuje debatę: anulowanie zadania (zapytania, karty odczytu) i wynik częściowy.
pub fn stop(state: &AppState, debate_id: &str) -> Result<(), String> {
    let task: Option<String> = state.with_read(|db| db.query_row("SELECT task_id FROM debates WHERE id=?1", [debate_id], |r| r.get(0)).optional())?.flatten();
    let live = task.as_deref().is_some_and(|t| state.with_read(|db| db.query_row("SELECT status IN ('queued','running','steering','waiting_approval','cancelling') FROM runtime_tasks WHERE id=?1", [t], |r| r.get::<_, bool>(0))).unwrap_or(false));
    if live { return crate::task_runtime::cancel(state, task.as_deref().unwrap_or_default()); }
    // Zadanie już nie żyje (np. restart albo błąd zapisu): domknij debatę, także w stanie przejściowym.
    let stuck = state.with_db(|db| db.execute("UPDATE debates SET status='running' WHERE id=?1 AND status IN ('finishing','stopping')", [debate_id]))?;
    if stuck > 0 { let _ = state.log("warning", "debate", "stop", "recovered", None, json!({"debate_id": debate_id}), "Domknięto debatę w stanie przejściowym"); }
    on_cancel(state, debate_id, true)
}

/// Wołane przez `task_runtime::cancel` dla zadań `mode='debate'` (także z panelu Zadania AI).
pub fn on_task_cancel(state: &AppState, task: &str) -> Result<(), String> {
    let debate: Option<String> = state.with_read(|db| db.query_row("SELECT id FROM debates WHERE task_id=?1", [task], |r| r.get(0)).optional())?;
    match debate { Some(debate) => on_cancel(state, &debate, false), None => Ok(()) }
}

fn changed_conv(state: &AppState, conv: &str, debate: &str) { state.emit("debate_changed", json!({"conversation_id": conv, "debate_id": debate})); state.changed(); }

/// `sync=false`: zadanie debaty żyje i samo zapisze wynik; `sync=true`: zadanie nie żyje, wynik częściowy od razu.
fn on_cancel(state: &AppState, debate: &str, sync: bool) -> Result<(), String> {
    let conv: String = state.with_db(|db| db.query_row("SELECT conversation_id FROM debates WHERE id=?1", [debate], |r| r.get(0)))?;
    let changed = state.with_db(|db| db.execute("UPDATE debates SET status='stopping',updated_at=?2 WHERE id=?1 AND status='running'", params![debate, now()]))?;
    state.with_db(|db| db.execute("UPDATE tool_runs SET status='cancelled' WHERE conversation_id=?1 AND kind='debate_read' AND status='pending_approval'", [&conv]))?;
    if changed == 0 { return Ok(()); }
    // Żywe zadanie debaty samo dokończy wynik (z podsumowaniem autora) po zauważeniu anulowania.
    if !sync { changed_conv(state, &conv, debate); return Ok(()); }
    if let Err(error) = write_result(state, debate, &End::Stopped, Summary::default(), None, &[]) {
        abort(state, debate, &error);
        let _ = state.with_db(|db| db.execute("UPDATE debates SET status='stopped' WHERE id=?1", [debate]));
        return Err(error);
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum End { Agreed { version: String, round: u8 }, Moderated { round: u8 }, NoAgreement { rounds: u8 }, Impasse { versions: String, round: u8 }, Stopped, Error(String) }

impl End {
    fn status(&self) -> &'static str { match self { Self::Agreed { .. } => "agreed", Self::Moderated { .. } => "moderated", Self::NoAgreement { .. } | Self::Impasse { .. } => "no_agreement", Self::Stopped => "stopped", Self::Error(_) => "error" } }
    fn line(&self) -> String {
        match self {
            Self::Agreed { version, round } => format!("zgoda — wersja {version}, runda {round}"),
            Self::Moderated { round } => format!("decyzja moderatora — koniec po rundzie {round}"),
            Self::NoAgreement { rounds } => format!("brak zgody po {rounds} rundach wymiany"),
            Self::Impasse { versions, round } => format!("brak zgody — impas: uczestnicy podtrzymują własne wersje ({versions}) w rundach {} i {round}", round.saturating_sub(1)),
            Self::Stopped => "zatrzymano przez użytkownika — wynik częściowy".into(),
            Self::Error(e) => format!("błąd — {e}"),
        }
    }
}

/// Wynik jednej wypowiedzi uczestnika.
struct Spoken { stance: Option<Stance>, error: Option<String>, raw: String, cost: Option<f64> }

fn stance_json(s: &Stance) -> Value {
    let (decision, version, read) = match &s.decision { Decision::Accept(v) => ("akceptuję", Some(v.clone()), None), Decision::Propose => ("proponuję", None, None),
        Decision::NeedRead(..) => ("potrzebuję odczytu", None, Some(Value::Array(s.reads.iter().map(|(c, p)| json!({"polecenie": c, "cel": p})).collect()))) };
    json!({"decyzja": decision, "akceptowana_wersja": version, "ocena": s.assessment, "poprawki": s.fixes, "zastrzeżenia": s.objections, "odczyt": read, "pewność": s.confidence})
}

fn decision_key(d: &Decision) -> &'static str { match d { Decision::Accept(_) => "accept", Decision::Propose => "propose", Decision::NeedRead(..) => "need_read" } }

/// Koszt zapytania: z odpowiedzi dostawcy, a gdy go brak — z ostatniego pomiaru api_usage o tym celu.
fn usage_cost(state: &AppState, conv: &str, purpose: &str, reported: Option<f64>) -> Option<f64> {
    reported.or_else(|| state.with_read(|db| db.query_row("SELECT cost_usd FROM api_usage WHERE conversation_id=?1 AND purpose=?2 ORDER BY rowid DESC LIMIT 1", params![conv, purpose], |r| r.get::<_, Option<f64>>(0)).optional()).ok().flatten().flatten())
}

async fn speak(state: &Arc<AppState>, conv: &str, party: &Party, cancel: &Arc<AtomicBool>, system: &str, prompt: &str, known: &[String]) -> Spoken {
    let purpose = format!("{}_debate_{}", party.speaker.kind().key(), party.tag);
    let mut cost: Option<f64> = None;
    let mut add = |c: Option<f64>| if let Some(c) = c { cost = Some(cost.unwrap_or(0.0) + c) };
    let mut first = party.speaker.ask(state, conv, &purpose, cancel.clone(), system, prompt).await;
    // Ucięta odpowiedź (limit długości): jedna ponowna próba z prośbą o krótsze stanowisko.
    if first.as_ref().err().is_some_and(|e| e.starts_with("[MODEL_OUTPUT_LIMIT]")) && !cancel.load(std::sync::atomic::Ordering::SeqCst) {
        let shorter = format!("{prompt}\n\nTwoja poprzednia odpowiedź była za długa i została ucięta. Odpowiedz krócej: ocena do 500 znaków, najwyżej 3 poprawki, sam obiekt JSON.");
        first = party.speaker.ask(state, conv, &purpose, cancel.clone(), system, &shorter).await;
    }
    let text = match first { Ok((text, c)) => { add(usage_cost(state, conv, &purpose, c)); text } Err(e) => return Spoken { stance: None, error: Some(crate::store::redact(&e)), raw: String::new(), cost } };
    let error = match parse_stance(&text, known) { Ok(stance) => return Spoken { stance: Some(stance), error: None, raw: text, cost }, Err(e) => e };
    if cancel.load(std::sync::atomic::Ordering::SeqCst) { return Spoken { stance: None, error: Some("Anulowano.".into()), raw: text, cost }; }
    let retry = format!("{prompt}\n\nTwoja odpowiedź nie była poprawnym JSON: {error}. Odpowiedz ponownie w formacie.");
    match party.speaker.ask(state, conv, &purpose, cancel.clone(), system, &retry).await {
        Ok((text, c)) => {
            add(usage_cost(state, conv, &purpose, c));
            match parse_stance(&text, known) {
                Ok(stance) => Spoken { stance: Some(stance), error: None, raw: text, cost },
                Err(e) => Spoken { stance: None, error: Some(format!("błąd formatu: {e}")), raw: text, cost },
            }
        }
        Err(e) => Spoken { stance: None, error: Some(crate::store::redact(&e)), raw: text, cost },
    }
}

fn describe(tag: char, version: Option<&str>, s: &Stance) -> String {
    let mut out = format!("Uczestnik {tag}{}: decyzja {}", version.map(|v| format!(" (wersja {v})")).unwrap_or_default(), stance_json(s)["decyzja"].as_str().unwrap_or(""));
    if let Decision::Accept(v) = &s.decision { out.push_str(&format!(" wersji {v}")); }
    out.push_str(&format!(", pewność {:.2}\nOcena: {}\n", s.confidence, s.assessment));
    if !s.fixes.is_empty() { out.push_str(&format!("Poprawki:\n{}\n", s.fixes.iter().enumerate().map(|(i, f)| format!("{}. {f}", i + 1)).collect::<Vec<_>>().join("\n"))); }
    if !s.objections.is_empty() { out.push_str(&format!("Zastrzeżenia: {}\n", s.objections.join("; "))); }
    out
}

/// Stan rozmowy uczestników między rundami.
#[derive(Default)]
struct Board {
    /// Identyfikator wersji → (uczestnik, stanowisko).
    versions: std::collections::BTreeMap<String, (char, Stance)>,
    /// Ostatnie poprawne stanowisko A i B z wersją, jeśli nadano.
    last: [Option<(Stance, Option<String>)>; 2],
    /// Dodatkowe informacje dla obu uczestników w następnej rundzie (wyniki odczytów, uwagi moderatora).
    notes: Vec<String>,
    /// Poprzednia runda zakończyła się impasem (obaj podtrzymali własne wersje) i uczestnicy dostali ostrzeżenie.
    impasse_warned: bool,
}

impl Board {
    fn prompt(&self, material: &str, me: usize, round: u8) -> String {
        let mut out = format!("# Materiał do oceny\n{material}");
        if round > 0 {
            let other = 1 - me;
            let tags = ['A', 'B'];
            out.push_str("\n# Stan debaty\n");
            match &self.last[other] { Some((s, v)) => out.push_str(&format!("\n## Ostatnie stanowisko drugiego uczestnika\n{}", describe(tags[other], v.as_deref(), s))), None => out.push_str("\n## Drugi uczestnik nie przedstawił poprawnego stanowiska.\n") }
            if let Some((s, v)) = &self.last[me] { out.push_str(&format!("\n## Twoje ostatnie stanowisko\n{}", describe(tags[me], v.as_deref(), s))); }
            out.push_str(&format!("\nZnane wersje (możesz zaakceptować jedną z nich): {}\n", if self.versions.is_empty() { "brak".into() } else { self.versions.keys().cloned().collect::<Vec<_>>().join(", ") }));
        }
        if !self.notes.is_empty() { out.push_str(&format!("\n# Informacje z poprzedniej rundy\n{}\n", self.notes.join("\n\n"))); }
        out
    }
}

/// Jedna wypowiedź debaty do zapisania w `debate_turns`; pola puste zostają `None`.
#[derive(Default)]
struct Turn<'a> { round: u8, speaker: &'a str, party: Option<&'a Party>, provider: &'a str, decision: Option<&'a str>, version: Option<&'a str>, accepted: Option<&'a str>, payload: &'a str, error: Option<&'a str>, cost: Option<f64> }

fn save_turn(state: &AppState, debate: &str, said: &Turn) -> Result<String, String> {
    let Turn { round, speaker, party, provider, decision, version, accepted, payload, error, cost } = *said;
    let turn = id();
    state.with_db(|db| db.execute("INSERT INTO debate_turns(id,debate_id,round,speaker,provider,model,decision,version,accepted_version,payload,error,cost_usd,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![turn, debate, round, speaker, provider, party.and_then(|p| p.speaker.model().map(str::to_string)), decision, version, accepted, crate::store::redact(payload), error.map(crate::store::redact), cost, now()]))?;
    Ok(turn)
}

fn changed(state: &AppState, debate: &str) {
    let conv: Option<String> = state.with_read(|db| db.query_row("SELECT conversation_id FROM debates WHERE id=?1", [debate], |r| r.get(0)).optional()).ok().flatten();
    state.emit("debate_changed", json!({"conversation_id": conv, "debate_id": debate}));
}

async fn run(state: Arc<AppState>, debate: String, settings: Settings, cancel: Arc<AtomicBool>) {
    let manifest=match crate::library::manifest(&state) {Ok(v)=>v,Err(e)=>{abort(&state,&debate,&e);return;}};
    crate::library::MANIFEST.scope(manifest,async {
    let end = match rounds(&state, &debate, &settings, &cancel).await { Ok(end) => end, Err(e) => End::Error(e) };
    if let Err(error) = finish(&state, &debate, end, &settings, &cancel).await {
        let _ = state.log("error", "debate", "finish", "error", None, json!({"debate_id": debate, "error": error}), "Nie udało się zapisać wyniku debaty");
        abort(&state, &debate, &error);
    }
    }).await;
}

async fn rounds(state: &Arc<AppState>, debate: &str, settings: &Settings, cancel: &Arc<AtomicBool>) -> Result<End, String> {
    let (conv, source): (String, String) = state.with_db(|db| db.query_row("SELECT conversation_id,source_message_id FROM debates WHERE id=?1", [debate], |r| Ok((r.get(0)?, r.get(1)?))))?;
    let material = material(state, &conv, &source)?;
    let parties = [party('A', &settings.a_provider, &settings.a_model), party('B', &settings.b_provider, &settings.b_model)];
    let moderator = (settings.moderator != "none").then(|| party('M', &settings.moderator, &settings.moderator_model));
    let mut board = Board::default();
    for round in 0..=settings.max_rounds {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) || !is_running(state, debate) { return Ok(End::Stopped); }
        state.with_db(|db| db.execute("UPDATE debates SET rounds=?2,updated_at=?3 WHERE id=?1", params![debate, round, now()]))?;
        changed(state, debate);
        let known: Vec<String> = board.versions.keys().cloned().collect();
        let reads = session_note(state, &conv).0;
        let prompts = [board.prompt(&material, 0, round), board.prompt(&material, 1, round)];
        let systems = [participant_system(&parties[0].name, round, reads), participant_system(&parties[1].name, round, reads)];
        let (a, b) = tokio::join!(speak(state, &conv, &parties[0], cancel, &systems[0], &prompts[0], &known), speak(state, &conv, &parties[1], cancel, &systems[1], &prompts[1], &known));
        if cancel.load(std::sync::atomic::Ordering::SeqCst) || !is_running(state, debate) { return Ok(End::Stopped); }
        board.notes.clear();
        let mut spoken = [a, b];
        // Bez udostępnionej sesji prośba o odczyt jest traktowana jak propozycja z oceną roboczą.
        if !reads {
            for (i, said) in spoken.iter_mut().enumerate() {
                if let Some(stance) = said.stance.as_mut().filter(|s| matches!(s.decision, Decision::NeedRead(..))) {
                    board.notes.push(format!("Uczestnik {} poprosił o odczyt „{}”: odczyty niedostępne (brak udostępnionej sesji terminala).", parties[i].tag, stance.reads.first().map(|r| r.0.as_str()).unwrap_or("")));
                    stance.decision = Decision::Propose;
                    stance.reads.clear();
                }
            }
        }
        let mut accepted = [None, None];
        let mut turns: [Option<String>; 2] = [None, None];
        for (i, said) in spoken.iter().enumerate() {
            let p = &parties[i];
            let provider = p.speaker.kind().key();
            match &said.stance {
                Some(stance) => {
                    let version = matches!(stance.decision, Decision::Propose).then(|| version_id(p.tag, round));
                    let acc = match &stance.decision { Decision::Accept(v) => Some(v.clone()), _ => None };
                    turns[i] = Some(save_turn(state, debate, &Turn { round, speaker: &p.tag.to_string(), party: Some(p), provider, decision: Some(decision_key(&stance.decision)), version: version.as_deref(), accepted: acc.as_deref(), payload: &stance_json(stance).to_string(), cost: said.cost, ..Turn::default() })?);
                    if let Some(v) = &version { board.versions.insert(v.clone(), (p.tag, stance.clone())); }
                    board.last[i] = Some((stance.clone(), version));
                    accepted[i] = Some(stance.clone());
                }
                None => {
                    let format = said.error.as_deref().is_some_and(|e| e.starts_with("błąd formatu"));
                    save_turn(state, debate, &Turn { round, speaker: &p.tag.to_string(), party: Some(p), provider, decision: Some(if format { "format_error" } else { "error" }), payload: &said.raw, error: said.error.as_deref(), cost: said.cost, ..Turn::default() })?;
                }
            }
        }
        changed(state, debate);
        let provider_errors = spoken.iter().filter(|s| s.stance.is_none() && !s.error.as_deref().is_some_and(|e| e.starts_with("błąd formatu"))).count();
        if provider_errors == 2 { return Ok(End::Error(format!("obaj uczestnicy zwrócili błąd w rundzie {round}: {}", spoken.iter().filter_map(|s| s.error.clone()).collect::<Vec<_>>().join(" | ")))); }
        let mut agreement = match (&accepted[0], &accepted[1]) { (Some(a), Some(b)) => agreed(a, b), _ => None };
        if let Some(m) = &moderator {
            if cancel.load(std::sync::atomic::Ordering::SeqCst) || !is_running(state, debate) { return Ok(End::Stopped); }
            let mut prompt = format!("# Materiał do oceny\n{material}\n# Runda {round} z {}\n", settings.max_rounds);
            for (i, said) in spoken.iter().enumerate() {
                match &said.stance { Some(st) => prompt.push_str(&format!("\n{}", describe(parties[i].tag, board.last[i].as_ref().and_then(|l| l.1.as_deref()), st))), None => prompt.push_str(&format!("\nUczestnik {}: brak poprawnego stanowiska ({})\n", parties[i].tag, said.error.as_deref().unwrap_or("błąd"))) }
            }
            prompt.push_str(&match &agreement { Some(v) => format!("\nObaj uczestnicy zaakceptowali wersję {v}. Oceń, czy to rzeczywista zgoda.\n"), None => "\nUczestnicy nie uzgodnili wspólnej wersji.\n".into() });
            let purpose = format!("{}_debate_moderator", m.speaker.kind().key());
            let (verdict, payload, error, cost) = match m.speaker.ask(state, &conv, &purpose, cancel.clone(), MODERATOR_SYSTEM, &prompt).await {
                Ok((text, c)) => {
                    let cost = usage_cost(state, &conv, &purpose, c);
                    match parse_verdict(&text) {
                        Ok((verdict, reason, remarks)) => {
                            // Uwagi moderatora trafiają do obu uczestników w następnej rundzie.
                            if !remarks.is_empty() { board.notes.push(format!("Uwagi moderatora: {remarks}")); }
                            (verdict.clone(), json!({"werdykt": verdict.key(), "uzasadnienie": reason, "uwagi_dla_uczestników": remarks}).to_string(), None, cost)
                        }
                        Err(e) => (Verdict::Continue, text, Some(format!("błąd formatu werdyktu: {e}")), cost),
                    }
                }
                Err(e) => (Verdict::Continue, String::new(), Some(crate::store::redact(&e)), None),
            };
            save_turn(state, debate, &Turn { round, speaker: "moderator", party: Some(m), provider: m.speaker.kind().key(), decision: Some(verdict.key()), payload: &payload, error: error.as_deref(), cost, ..Turn::default() })?;
            changed(state, debate);
            match verdict {
                Verdict::FalseAgreement => agreement = None,
                Verdict::Finish if agreement.is_none() => return Ok(End::Moderated { round }),
                _ => {}
            }
        }
        if let Some(version) = agreement { return Ok(End::Agreed { version, round }); }
        // Impas: obaj akceptują własne wersje. Pierwszy raz — ostrzeżenie, drugi raz z rzędu — koniec debaty.
        let own = |i: usize| match accepted[i].as_ref().map(|s| &s.decision) { Some(Decision::Accept(v)) => board.versions.get(v).is_some_and(|(tag, _)| *tag == parties[i].tag).then(|| v.clone()), _ => None };
        match (own(0), own(1)) {
            (Some(a), Some(b)) if board.impasse_warned => return Ok(End::Impasse { versions: format!("{a} vs {b}"), round }),
            (Some(a), Some(b)) => {
                board.impasse_warned = true;
                board.notes.push(format!("Impas: obaj uczestnicy podtrzymali własne wersje ({a} vs {b}). Zaakceptuj wersję drugiego uczestnika albo zaproponuj nową wersję kompromisową. Jeśli w tej rundzie obaj znowu podtrzymacie swoje wersje, debata zakończy się bez zgody."));
            }
            _ => board.impasse_warned = false,
        }
        if round < settings.max_rounds {
            for (i, said) in spoken.iter().enumerate() {
                let Some(stance) = said.stance.as_ref().filter(|s| matches!(s.decision, Decision::NeedRead(..))) else { continue };
                let mut cards = Vec::new();
                for (n, (command, purpose)) in stance.reads.iter().enumerate() {
                    if n >= MAX_READS { board.notes.push(format!("Odczyt uczestnika {} „{command}”: przekroczono limit odczytów ({MAX_READS} na rundę).", parties[i].tag)); continue; }
                    match stage_read(state, &conv, debate, parties[i].tag, &parties[i].name, command, purpose)? {
                        Some(card) => cards.push((card, command.clone(), purpose.clone())),
                        None => board.notes.push(format!("Odczyt uczestnika {} „{command}”: odczyty niedostępne (brak udostępnionej sesji terminala).", parties[i].tag)),
                    }
                }
                if let (Some(turn), Some((card, ..))) = (&turns[i], cards.first()) { state.with_db(|db| db.execute("UPDATE debate_turns SET read_tool_run_id=?2 WHERE id=?1", params![turn, card]))?; }
                for (card, command, purpose) in cards {
                    let outcome = wait_read(state, &card, cancel, debate).await;
                    board.notes.push(format!("Odczyt uczestnika {} ({}): `{command}`\n{outcome}", parties[i].tag, if purpose.is_empty() { "bez celu" } else { &purpose }));
                }
                changed(state, debate);
            }
            if cancel.load(std::sync::atomic::Ordering::SeqCst) || !is_running(state, debate) { return Ok(End::Stopped); }
        }
    }
    Ok(End::NoAgreement { rounds: settings.max_rounds })
}

/// Wynik debaty: ocena, poprawki i rozbieżności od autora (wykonawca albo moderator).
#[derive(Default, Debug)]
pub(crate) struct Summary { pub assessment: String, pub fixes: Vec<String>, pub disputes: Vec<String>, pub consensus: String, pub prompt: String }

pub(crate) fn parse_summary(text: &str) -> Summary {
    match extract_json(text) {
        Ok(v) => {
            let text = |names: &[&str]| field(&v, names).as_str().unwrap_or("").trim().to_string();
            Summary { assessment: text(&["ocena", "assessment"]), fixes: strings(field(&v, &["poprawki", "fixes"])), disputes: strings(field(&v, &["rozbieżności", "rozbieznosci", "disputes"])),
                consensus: text(&["konsensus", "consensus"]), prompt: text(&["prompt", "prompt_dla_wykonawcy"]) }
        }
        Err(_) => Summary { assessment: text.trim().to_string(), ..Summary::default() },
    }
}

/// Ostatnie poprawne stanowiska A i B (z wersjami) z bazy.
fn last_stances(state: &AppState, debate: &str) -> Result<Vec<(String, Option<String>, Value, u8)>, String> {
    state.with_read(|db| {
        let mut stmt = db.prepare("SELECT speaker,version,payload,round FROM debate_turns WHERE debate_id=?1 AND speaker IN ('A','B') AND decision IN ('accept','propose','need_read') ORDER BY round DESC, created_at DESC")?;
        let rows = stmt.query_map([debate], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, r.get::<_, u8>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out: Vec<(String, Option<String>, Value, u8)> = Vec::new();
        for (speaker, version, payload, round) in rows {
            if out.iter().any(|(s, ..)| *s == speaker) { continue; }
            out.push((speaker, version, serde_json::from_str(&payload).unwrap_or(Value::Null), round));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    })
}

/// Ostatnia wersja (propozycja) uczestnika.
fn last_version(state: &AppState, debate: &str, speaker: &str) -> Result<Option<(String, Value)>, String> {
    state.with_read(|db| db.query_row("SELECT version,payload FROM debate_turns WHERE debate_id=?1 AND speaker=?2 AND version IS NOT NULL ORDER BY round DESC LIMIT 1", params![debate, speaker],
        |r| Ok((r.get::<_, String>(0)?, serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or(Value::Null)))).optional())
}

fn version_payload(state: &AppState, debate: &str, version: &str) -> Result<Option<Value>, String> {
    state.with_read(|db| db.query_row("SELECT payload FROM debate_turns WHERE debate_id=?1 AND version=?2", params![debate, version], |r| r.get::<_, String>(0)).optional())
        .map(|p| p.and_then(|p| serde_json::from_str(&p).ok()))
}

/// Ostatnia wiadomość użytkownika przed ocenianą odpowiedzią (zadanie wykonawcy).
fn task_text(state: &AppState, debate: &str) -> Result<Option<String>, String> {
    state.with_read(|db| db.query_row("SELECT u.content FROM debates d JOIN messages s ON s.id=d.source_message_id JOIN messages u ON u.conversation_id=s.conversation_id AND u.role='user' AND u.rowid<s.rowid
        WHERE d.id=?1 ORDER BY u.rowid DESC LIMIT 1", [debate], |r| r.get::<_, String>(0)).optional())
}

/// Prompt zastępczy, gdy autor wyniku nie podał własnego: lista poprawek jako polecenie dla wykonawcy.
fn default_prompt(created: &str, fixes: &[String]) -> String {
    let date = chrono::DateTime::parse_from_rfc3339(created).map(|d| d.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string()).unwrap_or_else(|_| created.to_string());
    format!("Wykonaj poprawki uzgodnione w debacie ({date}): {}", fixes.iter().enumerate().map(|(i, f)| format!("{}) {f}", i + 1)).collect::<Vec<_>>().join(" "))
}

/// Blok kodu odporny na potrójne backticki w treści promptu.
fn fenced(text: &str) -> String {
    let mut fence = "```".to_string();
    while text.contains(&fence) { fence.push('`'); }
    format!("{fence}text\n{}\n{fence}", text.trim())
}

/// Materiał dla autora wyniku.
fn summary_prompt(state: &AppState, debate: &str, end: &End) -> Result<String, String> {
    let mut out = format!("Status debaty: {}\n", end.line());
    if let Some(task) = task_text(state, debate)? { out.push_str(&format!("\n## Zadanie użytkownika (punkt wyjścia dla promptu)\n{}\n", cut(&task, 4000))); }
    if let End::Agreed { version, .. } = end { if let Some(p) = version_payload(state, debate, version)? { out.push_str(&format!("\n## Uzgodniona wersja {version}\n{p}\n")); } }
    for speaker in ["A", "B"] { if let Some((v, p)) = last_version(state, debate, speaker)? { out.push_str(&format!("\n## Ostatnia wersja uczestnika {speaker} ({v})\n{p}\n")); } }
    for (speaker, _, payload, round) in last_stances(state, debate)? { out.push_str(&format!("\n## Ostatnie stanowisko {speaker} (runda {round})\n{payload}\n")); }
    Ok(out)
}

pub(crate) const SUMMARY_SYSTEM: &str = r#"Piszesz wynik debaty dwóch uczestników oceniających pracę agenta w terminalu. Odpowiadasz po polsku. Opierasz się wyłącznie na zadaniu, wersjach i stanowiskach uczestników; nie dodajesz ustaleń spoza nich.
Wynik ZAWSZE kończy się konsensusem. Przy zgodzie przyjmij uzgodnioną wersję. Przy braku zgody (impas, limit rund, decyzja moderatora, zatrzymanie) rozstrzygnij każdą sporną kwestię, ważąc argumenty i fakty z wyników poleceń, i połącz trafne elementy obu stanowisk w jedną wspólną wersję. Kwestię, której nie da się rozstrzygnąć bez danych, zamień na krok sprawdzający w poprawkach.
- "konsensus": 1–3 zdania wspólnego stanowiska i tego, jak rozstrzygnięto spory;
- "poprawki": uzgodnione kroki (najwyżej 8);
- "rozbieżności": sporne kwestie razem z rozstrzygnięciem, np. „X — przyjęto stanowisko A, bo …” (pusta lista, gdy sporów nie było);
- "prompt": gotowy, samodzielny prompt, który użytkownik wyśle wykonawcy (agentowi w terminalu), żeby wdrożył konsensus. Pisz w drugiej osobie i uszczegółów zadanie: cel; kontekst (co już zrobiono i co wykazała ocena); numerowane kroki z konkretnymi poleceniami, plikami i wartościami z materiału; kryteria akceptacji (jak sprawdzić, że gotowe); ograniczenia (czego nie zmieniać, co wymaga potwierdzenia). Prompt ma być zrozumiały bez znajomości debaty — bez odwołań typu „jak ustalono w debacie”. Do 4000 znaków.
Odpowiedz WYŁĄCZNIE obiektem JSON: {"ocena": "zwięzła ocena efektu pracy", "konsensus": "…", "poprawki": ["krok 1", "krok 2"], "rozbieżności": ["kwestia — rozstrzygnięcie"], "prompt": "…"}"#;

/// Autor wyniku (i wniosków): moderator, a bez moderatora wykonawca rozmowy.
pub(crate) fn result_author(state: &AppState, conv: &str, settings: &Settings) -> Result<Speaker, String> {
    if settings.moderator != "none" { Ok(party('M', &settings.moderator, &settings.moderator_model).speaker) } else { executor_speaker(state, conv) }
}

async fn finish(state: &Arc<AppState>, debate: &str, end: End, settings: &Settings, cancel: &Arc<AtomicBool>) -> Result<(), String> {
    let claimed = state.with_db(|db| db.execute("UPDATE debates SET status='finishing',updated_at=?2 WHERE id=?1 AND status IN ('running','stopping')", params![debate, now()]))?;
    // Po zatrzymaniu flaga anulowania jest ustawiona; podsumowanie dostaje własną.
    let fresh = Arc::new(AtomicBool::new(false));
    let cancel = if end == End::Stopped { &fresh } else { cancel };
    if claimed == 0 { return Ok(()); }
    changed(state, debate);
    let conv: String = state.with_db(|db| db.query_row("SELECT conversation_id FROM debates WHERE id=?1", [debate], |r| r.get(0)))?;
    let mut notes = Vec::new();
    let (summary, cost) = {
        let author = result_author(state, &conv, settings)?;
        let purpose = format!("{}_debate_summary", author.kind().key());
        let prompt = summary_prompt(state, debate, &end)?;
        match author.ask(state, &conv, &purpose, cancel.clone(), SUMMARY_SYSTEM, &prompt).await {
            Ok((text, c)) => { let cost = usage_cost(state, &conv, &purpose, c); save_turn(state, debate, &Turn { round: 0, speaker: "summary", provider: author.kind().key(), payload: &text, cost, ..Turn::default() })?; (parse_summary(&text), cost) }
            Err(e) => { notes.push(format!("Nie udało się przygotować podsumowania ({}): {}", author.kind().name(), crate::store::redact(&e))); (Summary::default(), None) }
        }
    };
    write_result(state, debate, &end, summary, cost, &notes)
}

fn money(v: Option<f64>) -> String { v.map(|v| format!("{v:.4} USD")).unwrap_or_else(|| "brak danych".into()) }

/// Składa wiadomość wyniku, zapisuje ją w rozmowie i w `debates`, kończy zadanie w tle.
fn write_result(state: &AppState, debate: &str, end: &End, mut summary: Summary, _author_cost: Option<f64>, notes: &[String]) -> Result<(), String> {
    let (conv, task, created): (String, Option<String>, String) = state.with_db(|db| db.query_row("SELECT conversation_id,task_id,created_at FROM debates WHERE id=?1", [debate], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))))?;
    let agreed_payload = match end { End::Agreed { version, .. } => version_payload(state, debate, version)?, _ => None };
    if summary.fixes.is_empty() { if let Some(p) = &agreed_payload { summary.fixes = strings(&p["poprawki"]); } }
    if summary.assessment.is_empty() { if let Some(p) = &agreed_payload { summary.assessment = p["ocena"].as_str().unwrap_or("").to_string(); } }
    let stances = last_stances(state, debate)?;
    let mut disputes = summary.disputes.clone();
    for (_, _, payload, _) in &stances { for o in strings(&payload["zastrzeżenia"]) { if !disputes.contains(&o) { disputes.push(o); } } }
    // Bez konsensusu autora wyniku (np. błąd podsumowania) zaznacz brak wspólnej wersji wprost.
    if matches!(end, End::NoAgreement { .. } | End::Impasse { .. } | End::Moderated { .. } | End::Stopped) && stances.len() == 2 && summary.consensus.is_empty() {
        let line = "Uczestnicy nie uzgodnili wspólnej wersji oceny i poprawek.".to_string();
        if !disputes.contains(&line) { disputes.push(line); }
    }
    if summary.prompt.is_empty() && !summary.fixes.is_empty() { summary.prompt = default_prompt(&created, &summary.fixes); }
    let mut text = format!("**Debata · wynik**\n\nStatus: {}\n", end.line());
    let stored: Vec<String> = state.with_read(|db| { let mut st = db.prepare("SELECT payload FROM debate_turns WHERE debate_id=?1 AND speaker='note' ORDER BY created_at")?; let rows = st.query_map([debate], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?; Ok(rows) })?;
    for note in stored.iter().chain(notes.iter()) { text.push_str(&format!("\n_{note}_\n")); }
    if !summary.assessment.is_empty() { text.push_str(&format!("\n**Ocena**\n\n{}\n", summary.assessment)); }
    if !matches!(end, End::Agreed { .. }) {
        let mut versions = String::new();
        for speaker in ["A", "B"] {
            if let Some((v, p)) = last_version(state, debate, speaker)? {
                versions.push_str(&format!("\n- **{v}** (uczestnik {speaker}): {}", p["ocena"].as_str().unwrap_or("")));
                for (i, f) in strings(&p["poprawki"]).iter().enumerate() { versions.push_str(&format!("\n  {}) {f}", i + 1)); }
            }
        }
        if !versions.is_empty() { text.push_str(&format!("\n**Ostatnie wersje uczestników**\n{versions}\n")); }
    }
    if !summary.consensus.is_empty() { text.push_str(&format!("\n**Konsensus**\n\n{}\n", summary.consensus)); }
    if !summary.fixes.is_empty() { text.push_str(&format!("\n**Poprawki**\n\n{}\n", summary.fixes.iter().enumerate().map(|(i, f)| format!("{}. {f}", i + 1)).collect::<Vec<_>>().join("\n"))); }
    let disputes_title = if summary.consensus.is_empty() { "Nierozstrzygnięte rozbieżności" } else { "Rozbieżności i ich rozstrzygnięcie" };
    if !disputes.is_empty() { text.push_str(&format!("\n**{disputes_title}**\n\n{}\n", disputes.iter().map(|d| format!("- {d}")).collect::<Vec<_>>().join("\n"))); }
    let costs: Vec<(String, Option<f64>)> = state.with_read(|db| {
        let mut stmt = db.prepare("SELECT speaker,sum(cost_usd) FROM debate_turns WHERE debate_id=?1 GROUP BY speaker ORDER BY speaker")?;
        let rows = stmt.query_map([debate], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?; Ok(rows)
    })?;
    let total = costs.iter().filter_map(|(_, c)| *c).fold(None, |acc: Option<f64>, c| Some(acc.unwrap_or(0.0) + c));
    let label = |s: &str| match s { "A" => "A", "B" => "B", "moderator" => "moderator", "summary" => "podsumowanie", other => other }.to_string();
    text.push_str(&format!("\nKoszt: {} ({})\n", money(total), costs.iter().map(|(s, c)| format!("{}: {}", label(s), money(*c))).collect::<Vec<_>>().join(", ")));
    let pending = crate::lessons::pending_in_conversation(state, &conv, debate).unwrap_or(0);
    if pending > 0 { text.push_str(&format!("\n_Niepotwierdzone wnioski z poprzednich debat tej rozmowy: {pending}. Jeśli poprawki zadziałały, potwierdź je w bibliotece (Skille i referencje)._\n")); }
    // Wynik kończy się gotowym promptem dla wykonawcy: do skopiowania albo wysłania przyciskiem „Zleć poprawki”.
    if !summary.prompt.is_empty() { text.push_str(&format!("\n**Prompt dla wykonawcy**\n\n{}\n", fenced(&summary.prompt))); }
    let payload = json!({"ocena": summary.assessment, "konsensus": summary.consensus, "poprawki": summary.fixes, "rozbieżności": disputes, "prompt": summary.prompt});
    let message = state.append_provider(&conv, "assistant", &text, "success", Some("debate"), None)?;
    let status = end.status();
    let error = match end { End::Error(e) => Some(e.clone()), _ => None };
    state.with_db(|db| {
        let tx = db.unchecked_transaction()?;
        tx.execute("INSERT INTO debate_turns(id,debate_id,round,speaker,provider,payload,created_at) VALUES(?1,?2,(SELECT rounds FROM debates WHERE id=?2),'result','app',?3,?4)", params![id(), debate, crate::store::redact(&payload.to_string()), now()])?;
        tx.execute("UPDATE debates SET status=?2,result=?3,result_message_id=?4,cost_usd=?5,error=?6,updated_at=?7 WHERE id=?1", params![debate, status, crate::store::redact(&text), message, total, error, now()])?;
        if let Some(task) = &task {
            tx.execute("UPDATE runtime_tasks SET status=CASE WHEN status IN ('cancelled','cancelling') THEN 'cancelled' WHEN ?2='error' THEN 'failed' ELSE 'completed' END,result=?3,cost_usd=?4,error=?5,updated_at=?6 WHERE id=?1", params![task, status, end.line(), total, error, now()])?;
        }
        tx.commit()
    })?;
    if let Some(task) = &task { crate::task_runtime::unregister_handle(state, task); let _ = crate::task_events::publish(state, task, Some(&conv), "task.finished", if status == "error" { "failed" } else { "completed" }, json!({"debate_id": debate, "status": status, "cost_usd": total})); }
    let _ = state.log(if status == "error" { "warning" } else { "info" }, "debate", "finish", status, Some(&conv), json!({"debate_id": debate, "status": status, "cost_usd": total}), "Zakończono debatę");
    changed(state, debate);
    state.changed();
    Ok(())
}

/// Awaryjne domknięcie debaty, której wyniku nie udało się zapisać: status `error`, zadanie `failed`, uchwyt zwolniony.
pub(crate) fn abort(state: &AppState, debate: &str, error: &str) {
    let error = crate::store::redact(error);
    let task: Option<String> = state.with_db(|db| db.query_row("SELECT task_id FROM debates WHERE id=?1", [debate], |r| r.get(0))).ok().flatten();
    let _ = state.with_db(|db| db.execute("UPDATE debates SET status='error',error=?2,updated_at=?3 WHERE id=?1 AND status IN ('running','finishing','stopping')", params![debate, error, now()]));
    if let Some(task) = task {
        let _ = state.with_db(|db| db.execute("UPDATE runtime_tasks SET status='failed',error=?2,updated_at=?3 WHERE id=?1 AND status IN ('queued','running','steering','waiting_approval','cancelling')", params![task, error, now()]));
        crate::task_runtime::unregister_handle(state, &task);
    }
    changed(state, debate);
    state.changed();
}

// ---------- Wyzwalanie, stan i komendy ----------

/// Ostatnia wiadomość asystenta tury (bez wyników debaty).
fn last_answer(state: &AppState, conv: &str) -> Result<Option<(String, String, i64)>, String> {
    state.with_read(|db| db.query_row("SELECT m.id,m.status,m.rowid FROM messages m LEFT JOIN message_provider mp ON mp.message_id=m.id
        WHERE m.conversation_id=?1 AND m.role='assistant' AND coalesce(mp.provider,'')<>'debate' AND NOT EXISTS(SELECT 1 FROM tool_runs t WHERE t.message_id=m.id) ORDER BY m.rowid DESC LIMIT 1", [conv],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional())
}

/// Automatyczny start po zakończonej turze wykonawcy (spec §1). Błędy tylko do logu.
pub fn after_turn(state: Arc<AppState>, conv: &str) {
    let result = (|| -> Result<Option<String>, String> {
        if !settings(&state, conv)?.enabled || active(&state, conv)?.is_some() { return Ok(None); }
        let (mode, provider): (String, String) = state.with_read(|db| db.query_row("SELECT c.mode,coalesce(cp.provider,'claude') FROM conversations c LEFT JOIN conversation_provider cp ON cp.conversation_id=c.id WHERE c.id=?1", [conv], |r| Ok((r.get(0)?, r.get(1)?))))?;
        // Agent lokalny działa w trybie `local`; Claude Code (wykonawca z własnymi narzędziami) w każdym trybie.
        if !matches!(provider.as_str(),"claude_code"|"codex") && mode != "local" { return Ok(None); }
        // Ostatnia wiadomość rozmowy musi być odpowiedzią końcową wykonawcy (nie kartą, błędem ani wynikiem debaty).
        let last: Option<(String, String, String, bool)> = state.with_read(|db| db.query_row("SELECT m.id,m.role,coalesce(mp.provider,''),EXISTS(SELECT 1 FROM tool_runs t WHERE t.message_id=m.id) FROM messages m LEFT JOIN message_provider mp ON mp.message_id=m.id WHERE m.conversation_id=?1 ORDER BY m.rowid DESC LIMIT 1", [conv],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional())?;
        let Some((last_id, role, last_provider, card)) = last else { return Ok(None) };
        if role != "assistant" || last_provider == "debate" || card { return Ok(None); }
        if matches!(provider.as_str(),"claude_code"|"codex") && last_provider != provider { return Ok(None); }
        let Some((answer, status, rowid)) = last_answer(&state, conv)? else { return Ok(None) };
        if answer != last_id || status != "success" { return Ok(None); }
        let (work, pending): (i64, i64) = state.with_read(|db| db.query_row("SELECT
            (SELECT count(*) FROM tool_runs t JOIN messages m ON m.id=t.message_id WHERE t.conversation_id=?1 AND t.kind<>'debate_read' AND (?3<>'claude_code' OR t.kind='claude_code_tool') AND m.rowid>(SELECT coalesce(max(rowid),0) FROM messages WHERE conversation_id=?1 AND role='user' AND rowid<?2) AND m.rowid<?2),
            (SELECT count(*) FROM tool_runs WHERE conversation_id=?1 AND status='pending_approval')", params![conv, rowid, provider], |r| Ok((r.get(0)?, r.get(1)?))))?;
        if work == 0 || pending > 0 { return Ok(None); }
        start(state.clone(), conv, &answer).map(Some)
    })();
    match result {
        Ok(Some(debate)) => { let _ = state.log("info", "debate", "start", "auto", Some(conv), json!({"debate_id": debate}), "Debata uruchomiona po zakończeniu pracy"); }
        Ok(None) => {}
        Err(error) => {
            let _ = state.log("warning", "debate", "start", "error", Some(conv), json!({"error": error}), "Nie uruchomiono debaty po zakończeniu pracy");
            let _ = state.append(conv, "notice", &format!("Debata nie wystartowała: {error}"), "error");
        }
    }
}

pub const BUSY: &str = "Trwa debata. Zatrzymaj ją albo poczekaj na wynik.";

/// Blokada nowej wiadomości w rozmowie z trwającą debatą.
pub fn ensure_idle(state: &AppState, conv: &str) -> Result<(), String> {
    if active(state, conv)?.is_some() { Err(BUSY.into()) } else { Ok(()) }
}

/// Stan ostatniej debaty rozmowy dla panelu.
pub fn state_json(state: &AppState, conv: &str) -> Result<Value, String> {
    let head: Option<(String, String, String, i64, Option<f64>, Option<String>, Option<String>, String, String)> = state.with_read(|db| db.query_row(
        "SELECT id,settings_json,status,rounds,cost_usd,result_message_id,error,created_at,updated_at FROM debates WHERE conversation_id=?1 ORDER BY created_at DESC, rowid DESC LIMIT 1", [conv],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))).optional())?;
    let Some((id, raw, status, round, cost, result_message, error, created, updated)) = head else { return Ok(Value::Null) };
    let settings: Settings = serde_json::from_str(&raw).unwrap_or_default();
    let turns: Vec<Value> = state.with_read(|db| {
        let mut st = db.prepare("SELECT id,round,speaker,provider,model,decision,version,accepted_version,payload,error,read_tool_run_id,cost_usd,created_at FROM debate_turns WHERE debate_id=?1 ORDER BY rowid")?;
        let rows = st.query_map([&id], |r| Ok(json!({"id": r.get::<_, String>(0)?, "round": r.get::<_, i64>(1)?, "speaker": r.get::<_, String>(2)?, "provider": r.get::<_, String>(3)?, "model": r.get::<_, Option<String>>(4)?,
            "decision": r.get::<_, Option<String>>(5)?, "version": r.get::<_, Option<String>>(6)?, "accepted_version": r.get::<_, Option<String>>(7)?, "payload": r.get::<_, String>(8)?, "error": r.get::<_, Option<String>>(9)?,
            "read_tool_run_id": r.get::<_, Option<String>>(10)?, "cost_usd": r.get::<_, Option<f64>>(11)?, "created_at": r.get::<_, String>(12)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let reads: Vec<Value> = state.with_read(|db| {
        let mut st = db.prepare("SELECT t.id,t.script,t.explanation,t.status,t.exit_code,m.content FROM tool_runs t JOIN messages m ON m.id=t.message_id WHERE t.kind='debate_read' AND t.external_id=?1 ORDER BY t.rowid")?;
        let rows = st.query_map([&id], |r| Ok(json!({"id": r.get::<_, String>(0)?, "command": r.get::<_, String>(1)?, "explanation": r.get::<_, String>(2)?, "status": r.get::<_, String>(3)?, "exit_code": r.get::<_, Option<i32>>(4)?, "label": r.get::<_, String>(5)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let running = matches!(status.as_str(), "running" | "finishing" | "stopping");
    let spent = turns.iter().filter_map(|t| t["cost_usd"].as_f64()).fold(None, |a: Option<f64>, c| Some(a.unwrap_or(0.0) + c));
    // Kto teraz mówi: brakujące wypowiedzi bieżącej rundy, odczyty, moderator albo autor wyniku.
    let mut speaking: Vec<&str> = Vec::new();
    if status == "finishing" { speaking.push("summary"); } else if status == "running" {
        let said = |who: &str| turns.iter().any(|t| t["round"] == round && t["speaker"] == who);
        if reads.iter().any(|r| r["status"] == "pending_approval" || r["status"] == "running") { speaking.push("read"); }
        else if !said("A") || !said("B") { if !said("A") { speaking.push("A"); } if !said("B") { speaking.push("B"); } }
        else if settings.moderator != "none" && !said("moderator") { speaking.push("moderator"); }
    }
    // Od kiedy trwa bieżący etap (do licznika „czekam na … (0:27)”): ostatnia wypowiedź albo start debaty.
    let since = turns.iter().filter_map(|t| t["created_at"].as_str()).max().map(str::to_string).unwrap_or_else(|| created.clone());
    Ok(json!({"id": id, "status": status, "running": running, "round": round, "speaking_since": since, "max_rounds": settings.max_rounds, "settings": settings, "cost_usd": cost.or(spent),
        "result_message_id": result_message, "error": error, "created_at": created, "updated_at": updated, "turns": turns, "reads": reads, "speaking": speaking}))
}

/// Tekst wiadomości „Zleć poprawki”: prompt dla wykonawcy z wyniku, a w starszych wynikach lista poprawek.
pub fn fix_prompt(state: &AppState, debate: &str) -> Result<String, String> {
    let (created, payload): (String, Option<String>) = state.with_read(|db| db.query_row("SELECT d.created_at,(SELECT payload FROM debate_turns WHERE debate_id=d.id AND speaker='result' ORDER BY rowid DESC LIMIT 1) FROM debates d WHERE d.id=?1", [debate], |r| Ok((r.get(0)?, r.get(1)?))))?;
    let payload = payload.and_then(|p| serde_json::from_str::<Value>(&p).ok()).unwrap_or(Value::Null);
    if let Some(prompt) = payload["prompt"].as_str().map(str::trim).filter(|p| !p.is_empty()) { return Ok(prompt.to_string()); }
    let fixes = strings(&payload["poprawki"]);
    if fixes.is_empty() { return Err("Debata nie uzgodniła żadnych poprawek.".into()); }
    Ok(default_prompt(&created, &fixes))
}

#[tauri::command]
pub fn start_debate(state: tauri::State<'_, Arc<AppState>>, conversation_id: String) -> Result<String, String> {
    let (source, _, _) = last_answer(&state, &conversation_id)?.ok_or("Brak odpowiedzi asystenta do oceny.")?;
    start(state.inner().clone(), &conversation_id, &source)
}

#[tauri::command]
pub fn debate_state(state: tauri::State<'_, Arc<AppState>>, conversation_id: String) -> Result<Value, String> { state_json(&state, &conversation_id) }

#[tauri::command]
pub fn stop_debate(state: tauri::State<'_, Arc<AppState>>, debate_id: String) -> Result<(), String> { stop(&state, &debate_id) }

#[tauri::command]
pub fn debate_fix(state: tauri::State<'_, Arc<AppState>>, debate_id: String) -> Result<String, String> { fix_prompt(&state, &debate_id) }

#[tauri::command]
pub fn debate_settings(state: tauri::State<'_, Arc<AppState>>, conversation_id: String) -> Result<Settings, String> { settings(&state, &conversation_id) }

#[tauri::command]
pub fn save_debate_settings(state: tauri::State<'_, Arc<AppState>>, conversation_id: String, settings: Settings) -> Result<Value, String> {
    let saved = save_settings(&state, &conversation_id, settings)?;
    let executor = state.provider(&conversation_id)?;
    Ok(json!({"settings": saved, "warning": warning(&saved, &executor)}))
}

#[cfg(test)]
pub(crate) mod tests;
