//! Rejestr stanu zadania (A2 planu oszczędności tokenów). Zamiast swobodnego streszczenia model zwija starsze kroki do **poprawki rejestru**
//! (JSON ze schematem). Rejestr ma stałą strukturę: cel, decyzje, stan bieżący, zrobione, otwarte, fakty (każdy z źródłem).
//! Decyzje i fakty są tylko dopisywane (przycinane od najstarszych po przekroczeniu limitu), cel zmienia się tylko świadomie,
//! więc kolejne zwinięcia nie gubią celu ani decyzji. W kontekście rejestr występuje raz (jako treść najnowszego zwinięcia).

use crate::store::{now, redact, AppState};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const ITEM_CHARS: usize = 300;
const GOAL_CHARS: usize = 600;
const MAX_DECISIONS: usize = 20;
const MAX_DONE: usize = 20;
const MAX_OPEN: usize = 15;
const MAX_FACTS: usize = 30;
/// Górny limit wyrenderowanego rejestru w znakach (`estimate_tokens` liczy len/2, czyli ok. 1,5 tys. tokenów).
pub const RENDER_CHARS: usize = 3000;

pub fn install(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS task_state(
        conversation_id TEXT PRIMARY KEY, first_rowid INTEGER NOT NULL DEFAULT 0, goal TEXT NOT NULL DEFAULT '', decisions TEXT NOT NULL DEFAULT '[]',
        current_state TEXT NOT NULL DEFAULT '', done TEXT NOT NULL DEFAULT '[]', open_items TEXT NOT NULL DEFAULT '[]', facts TEXT NOT NULL DEFAULT '[]',
        updated_at TEXT NOT NULL);")
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Fact { pub text: String, pub source: String }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Register {
    pub task_id: String,
    /// Początek łańcucha zwinięć (rowid pierwszego zwiniętego kroku tury); inny początek = nowa tura = nowy rejestr.
    pub first_rowid: i64,
    pub goal: String,
    pub decisions: Vec<String>,
    pub current_state: String,
    pub done: Vec<String>,
    pub open_items: Vec<String>,
    pub facts: Vec<Fact>,
}

impl Register {
    pub fn is_empty(&self) -> bool {
        self.goal.is_empty() && self.decisions.is_empty() && self.current_state.is_empty() && self.done.is_empty() && self.open_items.is_empty() && self.facts.is_empty()
    }
}

pub fn load(state: &AppState, conv: &str) -> Result<Option<Register>, String> {
    state.with_read(|db| {
        db.query_row("SELECT first_rowid,goal,decisions,current_state,done,open_items,facts,task_id FROM task_state WHERE conversation_id=?1", [conv], |r| {
            let list = |index: usize| -> rusqlite::Result<Vec<String>> { Ok(serde_json::from_str(&r.get::<_, String>(index)?).unwrap_or_default()) };
            Ok(Register {
                task_id:r.get(7)?,
                first_rowid: r.get(0)?, goal: r.get(1)?, decisions: list(2)?, current_state: r.get(3)?, done: list(4)?, open_items: list(5)?,
                facts: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(),
            })
        }).optional()
    })
}

pub fn save(state: &AppState, conv: &str, register: &Register) -> Result<(), String> {
    state.with_db(|db| db.execute(
        "INSERT INTO task_state(conversation_id,first_rowid,goal,decisions,current_state,done,open_items,facts,updated_at,task_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(conversation_id) DO UPDATE SET task_id=excluded.task_id,first_rowid=excluded.first_rowid,goal=excluded.goal,decisions=excluded.decisions,current_state=excluded.current_state,
            done=excluded.done,open_items=excluded.open_items,facts=excluded.facts,updated_at=excluded.updated_at",
        params![conv, register.first_rowid, register.goal, serde_json::to_string(&register.decisions).unwrap(), register.current_state, serde_json::to_string(&register.done).unwrap(),
            serde_json::to_string(&register.open_items).unwrap(), serde_json::to_string(&register.facts).unwrap(), now(),register.task_id]).map(|_| ()))
}

/// Poprawka rejestru zwrócona przez model. Pola nieobecne = bez zmian.
#[derive(Debug, Default, PartialEq)]
pub struct Patch {
    pub goal: Option<String>,
    pub decisions_add: Vec<String>,
    pub current_state: Option<String>,
    pub done_add: Vec<String>,
    /// Pełna lista otwartych spraw (zastępuje poprzednią); `None` = bez zmian.
    pub open_items: Option<Vec<String>>,
    pub facts_add: Vec<Fact>,
}

pub const PATCH_SCHEMA: &str = r#"{"goal": "cel zadania (tylko gdy rejestr jest pusty albo cel faktycznie się zmienił)", "decisions_add": ["nowa decyzja"], "current_state": "gdzie jesteśmy teraz", "done_add": ["co zostało zrobione w tych krokach"], "open_items": ["pełna aktualna lista otwartych spraw"], "facts_add": [{"text": "ustalony fakt", "source": "id wyniku, z którego pochodzi, np. run-12"}]}"#;

fn strings(value: &Value, key: &str) -> Result<Vec<String>, String> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Array(items)) => items.iter().map(|item| item.as_str().map(|text| text.to_string()).ok_or_else(|| format!("pole {key} musi zawierać same teksty"))).collect(),
        Some(_) => Err(format!("pole {key} musi być tablicą")),
    }
}
fn text_field(value: &Value, key: &str) -> Result<Option<String>, String> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("pole {key} musi być tekstem")),
    }
}

/// Wyciąga obiekt JSON z odpowiedzi modelu (dopuszcza otoczkę ``` i tekst wokół) i waliduje go względem schematu poprawki.
pub fn parse_patch(text: &str) -> Result<Patch, String> {
    let (start, end) = (text.find('{'), text.rfind('}'));
    let (Some(start), Some(end)) = (start, end) else { return Err("odpowiedź nie zawiera obiektu JSON".into()) };
    if end < start { return Err("odpowiedź nie zawiera obiektu JSON".into()); }
    let value: Value = serde_json::from_str(&text[start..=end]).map_err(|error| format!("niepoprawny JSON poprawki rejestru: {error}"))?;
    if !value.is_object() { return Err("poprawka rejestru musi być obiektem".into()); }
    let facts = match value.get("facts_add") {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(items)) => items.iter().map(|item| {
            let text = item.get("text").and_then(Value::as_str).ok_or("fakt musi mieć pole text")?;
            let source = item.get("source").and_then(Value::as_str).unwrap_or("").trim();
            if source.is_empty() { return Err("fakt musi mieć pole source (id wyniku)".to_string()); }
            Ok(Fact { text: text.into(), source: source.into() })
        }).collect::<Result<Vec<_>, String>>()?,
        Some(_) => return Err("pole facts_add musi być tablicą".into()),
    };
    let open_items = match value.get("open_items") { None | Some(Value::Null) => None, Some(_) => Some(strings(&value, "open_items")?) };
    let patch = Patch { goal: text_field(&value, "goal")?, decisions_add: strings(&value, "decisions_add")?, current_state: text_field(&value, "current_state")?,
        done_add: strings(&value, "done_add")?, open_items, facts_add: facts };
    if patch == Patch::default() { return Err("poprawka rejestru jest pusta".into()); }
    Ok(patch)
}

fn clean(state: &AppState, text: &str, limit: usize) -> String {
    let scrubbed = crate::vault::scrub(state, &redact(text.trim()));
    scrubbed.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(limit).collect()
}
fn push_unique(list: &mut Vec<String>, item: String, max: usize) {
    if item.is_empty() || list.iter().any(|existing| existing == &item) { return; }
    list.push(item);
    while list.len() > max { list.remove(0); }
}

/// Łączy poprawkę z rejestrem: teksty redagowane (`redact` + sekrety z sejfu), decyzje/zrobione/fakty tylko dopisywane, cel zmieniany wyłącznie przez poprawkę.
pub fn apply_patch(state: &AppState, mut register: Register, patch: Patch) -> Register {
    if register.task_id.is_empty() {if let Some(goal) = patch.goal { let goal = clean(state, &goal, GOAL_CHARS); if !goal.is_empty() { register.goal = goal; } }}
    for decision in patch.decisions_add { push_unique(&mut register.decisions, clean(state, &decision, ITEM_CHARS), MAX_DECISIONS); }
    if let Some(current) = patch.current_state { let current = clean(state, &current, 600); if !current.is_empty() { register.current_state = current; } }
    for done in patch.done_add { push_unique(&mut register.done, clean(state, &done, ITEM_CHARS), MAX_DONE); }
    if let Some(open) = patch.open_items {
        register.open_items = open.iter().map(|item| clean(state, item, ITEM_CHARS)).filter(|item| !item.is_empty()).take(MAX_OPEN).collect();
    }
    for fact in patch.facts_add {
        let (text, source) = (clean(state, &fact.text, ITEM_CHARS), clean(state, &fact.source, 60));
        if text.is_empty() || source.is_empty() || register.facts.iter().any(|existing| existing.text == text) { continue; }
        register.facts.push(Fact { text, source });
        while register.facts.len() > MAX_FACTS { register.facts.remove(0); }
    }
    register
}

/// Tekst rejestru do kontekstu (≤ `RENDER_CHARS`). Przy przekroczeniu najpierw odpadają opisy wykonanych czynności, następnie starsze fakty; cel, bieżące ustalenia,
/// stan i otwarte sprawy zostają.
pub fn render(register: &Register) -> String {
    let mut view = register.clone();
    loop {
        let text = render_once(&view);
        if text.chars().count() <= RENDER_CHARS { return text; }
        if !view.done.is_empty() { view.done.remove(0); }
        else if view.facts.len()>1 { view.facts.remove(0); }
        else if view.decisions.len() > 3 { view.decisions.remove(0); }
        else if view.open_items.len()>3 {view.open_items.remove(0);}
        else if !view.decisions.is_empty() {view.decisions.remove(0);}
        else { return text.chars().take(RENDER_CHARS).collect(); }
    }
}
fn render_once(register: &Register) -> String {
    let mut out = String::from("REJESTR STANU ZADANIA\n");
    let section = |out: &mut String, title: &str, items: &[String]| { if !items.is_empty() { out.push_str(&format!("{title}:\n")); for item in items { out.push_str(&format!("- {item}\n")); } } };
    if !register.goal.is_empty() { out.push_str(&format!("Cel: {}\n", register.goal)); }
    section(&mut out, "Wnioski robocze modelu (nie ograniczenia ani zgody użytkownika)", &register.decisions);
    if !register.current_state.is_empty() { out.push_str(&format!("Stan bieżący: {}\n", register.current_state)); }
    section(&mut out, "Zrobione", &register.done);
    section(&mut out, "Otwarte", &register.open_items);
    if !register.facts.is_empty() { out.push_str("Fakty (źródło w nawiasie; pełny wynik w historii):\n"); for fact in &register.facts { out.push_str(&format!("- {} [{}]\n", fact.text, fact.source)); } }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (AppState, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (AppState::open(&dir.path().join("ts.sqlite3")).unwrap(), dir)
    }

    #[test]
    fn parses_patch_with_code_fence_and_rejects_garbage() {
        let patch = parse_patch("Oto poprawka:\n```json\n{\"goal\":\"Zaktualizować Zabbix\",\"facts_add\":[{\"text\":\"wersja 6.0\",\"source\":\"run-1\"}]}\n```").unwrap();
        assert_eq!(patch.goal.as_deref(), Some("Zaktualizować Zabbix"));
        assert_eq!(patch.facts_add, vec![Fact { text: "wersja 6.0".into(), source: "run-1".into() }]);
        for bad in ["brak json", "{\"goal\": 5}", "{}", "{\"facts_add\":[{\"text\":\"x\"}]}", "{\"decisions_add\":\"nie tablica\"}", "[1,2]"] {
            assert!(parse_patch(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn patch_is_redacted_and_facts_keep_their_source() {
        let (state, _dir) = state();
        let patch = parse_patch("{\"decisions_add\":[\"Użyć klucza sk-abcdefghijklmnopqrstuvwxyz1234567890\"],\"facts_add\":[{\"text\":\"host db1\",\"source\":\"run-4\"}]}").unwrap();
        let register = apply_patch(&state, Register::default(), patch);
        assert!(!register.decisions[0].contains("sk-abcdefghijklmnopqrstuvwxyz1234567890"), "{:?}", register.decisions);
        assert_eq!(register.facts[0].source, "run-4");
    }

    #[test]
    fn register_roundtrips_through_the_database() {
        let (state, _dir) = state();
        let conv = state.create_with_provider("openai").unwrap()["id"].as_str().unwrap().to_string();
        assert!(load(&state, &conv).unwrap().is_none());
        let register = apply_patch(&state, Register { first_rowid: 7, ..Default::default() }, parse_patch("{\"goal\":\"G\",\"decisions_add\":[\"D\"],\"open_items\":[\"O\"],\"facts_add\":[{\"text\":\"F\",\"source\":\"run-1\"}]}").unwrap());
        save(&state, &conv, &register).unwrap();
        assert_eq!(load(&state, &conv).unwrap().unwrap(), register);
    }

    /// Test „złoty”: po 5 kolejnych zwinięciach (poprawkach) rejestr nadal zawiera cel i decyzje z pierwszego.
    #[test]
    fn goal_and_decisions_survive_five_consecutive_patches() {
        let (state, _dir) = state();
        let mut register = apply_patch(&state, Register::default(), parse_patch("{\"goal\":\"Zaktualizować Zabbix do 7.0\",\"decisions_add\":[\"Najpierw kopia bazy\"],\"current_state\":\"start\"}").unwrap());
        for n in 1..=5 {
            let patch = parse_patch(&format!("{{\"current_state\":\"etap {n}\",\"done_add\":[\"krok {n}\"],\"facts_add\":[{{\"text\":\"fakt {n}\",\"source\":\"run-{n}\"}}],\"decisions_add\":[\"decyzja {n}\"]}}")).unwrap();
            register = apply_patch(&state, register, patch);
        }
        let text = render(&register);
        assert!(text.contains("Cel: Zaktualizować Zabbix do 7.0") && text.contains("Najpierw kopia bazy") && text.contains("decyzja 5") && text.contains("fakt 1 [run-1]"), "{text}");
        assert_eq!(register.current_state, "etap 5");
    }

    #[test]
    fn render_stays_within_the_limit_and_keeps_goal_and_decisions() {
        let mut register = Register { goal: "CEL".into(), decisions: vec!["DECYZJA".into()], open_items: vec!["OTWARTE".into()], ..Default::default() };
        for n in 0..30 { register.facts.push(Fact { text: format!("fakt {n} {}", "x".repeat(250)), source: format!("run-{n}") }); register.done.push(format!("zrobione {n} {}", "y".repeat(250))); }
        let text = render(&register);
        assert!(text.chars().count() <= RENDER_CHARS, "{}", text.chars().count());
        assert!(text.contains("CEL") && text.contains("DECYZJA") && text.contains("OTWARTE"));
    }
}

#[cfg(test)] mod working_fact_tests {
 use super::*;
 #[test] fn readings_do_not_displace_working_facts(){
 let mut r=Register{goal:"Edytuj skrypt".into(),facts:vec![Fact{text:"JOIN users_companies.company_id = companies.id; users.email; users.phone".into(),source:"Rschema".into()}],..Default::default()};
 for n in 0..20 {r.done.push(format!("Odczyt {n}: {}","opis starej rozmowy ".repeat(12)));}
 let text=render(&r);assert!(text.contains("users.email")&&text.contains("Rschema"));assert!(text.chars().count()<=RENDER_CHARS);assert_eq!(r.done.len(),20);
 }
}
