//! Ręczne porównanie A/B historii tekstowej i natywnej na prawdziwych dostawcach (PŁATNE wywołania).
//!
//! Uruchomienie (na KOPII danych, nigdy na bazie używanej przez aplikację):
//!   XDG_DATA_HOME=<katalog z kopią Quaestor/> QUAESTOR_LIVE_AB=1 [LIVE_PROVIDERS=openrouter,openai] [LIVE_REPS=1] \
//!   cargo test live_native_history_ab -- --ignored --nocapture
//! Każdy przebieg ma budżet 40 kroków, 15 minut i 0,50 USD, wyłączony fallback i autonaukę. Wypisywane są tylko liczby i początek odpowiedzi.
use crate::openrouter::{self, Provider};
use crate::store::AppState;
use std::sync::Arc;

fn provider_from(name: &str) -> Option<Provider> { Provider::from_name(name.trim()) }

/// Czy `XDG_DATA_HOME` wskazuje bezpieczną KOPIĘ danych: niepusta, bezwzględna ścieżka różna od prawdziwego katalogu danych użytkownika.
fn is_safe_data_copy(xdg: Option<&str>, home: &str) -> bool {
    let Some(xdg) = xdg.map(str::trim).filter(|value| !value.is_empty()) else { return false; };
    let (xdg, real) = (std::path::Path::new(xdg), std::path::Path::new(home).join(".local/share"));
    xdg.is_absolute() && std::fs::canonicalize(xdg).ok() != std::fs::canonicalize(&real).ok() && xdg != real
}

#[test]
fn data_copy_guard_rejects_empty_relative_and_real_data_directories() {
    // Use existing, native absolute paths: `/tmp` is not absolute on Windows,
    // and canonicalizing two missing paths returns None for both.
    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path().join("home");
    let real = home.join(".local/share");
    let copy = fixture.path().join("copy");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::create_dir_all(&copy).unwrap();
    let home = home.to_str().unwrap();
    assert!(!is_safe_data_copy(None, &home));
    assert!(!is_safe_data_copy(Some(""), &home));
    assert!(!is_safe_data_copy(Some("  "), &home));
    assert!(!is_safe_data_copy(Some("kopia/danych"), &home));
    assert!(!is_safe_data_copy(Some(&format!("{home}/.local/share")), &home));
    assert!(!is_safe_data_copy(Some(&format!("{home}/.local/share/")), &home));
    assert!(is_safe_data_copy(copy.to_str(), &home));
}

fn prepare_folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [("README.md", "# Projekt Alfa\nBiblioteka do konwersji jednostek."), ("docs/README.md", "# Dokumentacja\nOpis instalacji i konfiguracji."),
        ("docs/api/README.md", "# API\nPunkty końcowe i przykłady zapytań."), ("tools/README.md", "# Narzędzia\nSkrypty pomocnicze do wydań."),
        ("tools/ci/README.md", "# CI\nOpis potoku budowania."), ("examples/README.md", "# Przykłady\nMałe programy demonstracyjne."),
        ("docs/guides/README.md", "# Poradniki\nKrótkie instrukcje krok po kroku."), ("docs/guides/advanced/README.md", "# Zaawansowane\nTematy dla doświadczonych użytkowników."),
        ("src/README.md", "# Źródła\nUkład modułów."), ("tools/ci/jobs/README.md", "# Zadania CI\nOpis zadań potoku."),
        ("src/main.rs", "fn main() {\n    println!(\"a\");\n}\n"), ("src/lib.rs", "pub fn a() {}\npub fn b() {}\npub fn c() {}\n"), ("src/util.rs", "// util\nfn x() {}\n"),
        ("src/net/mod.rs", "mod a;\nmod b;\nmod c;\nmod d;\nmod e;\n"), ("src/net/a.rs", "fn a() {}\n"), ("src/net/b.rs", "fn b() {}\nfn b2() {}\n"),
        ("docs/notatki.txt", "luźne notatki")] {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
    dir
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "Płatne wywołania modeli; wymaga QUAESTOR_LIVE_AB=1 i XDG_DATA_HOME wskazującego kopię danych"]
async fn live_native_history_ab() {
    if std::env::var("QUAESTOR_LIVE_AB").as_deref() != Ok("1") { eprintln!("Pominięto: ustaw QUAESTOR_LIVE_AB=1."); return; }
    let providers: Vec<Provider> = std::env::var("LIVE_PROVIDERS").unwrap_or_else(|_| "openrouter".into()).split(',').filter_map(provider_from).collect();
    let reps: usize = std::env::var("LIVE_REPS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let home = std::env::var("HOME").expect("HOME");
    assert!(is_safe_data_copy(std::env::var("XDG_DATA_HOME").ok().as_deref(), &home), "XDG_DATA_HOME musi wskazywać niepustą, bezwzględną KOPIĘ danych (nie ~/.local/share)");
    let path = crate::platform::data_dir().unwrap().join(crate::platform::DB_FILE);
    assert!(path.starts_with(std::env::var("XDG_DATA_HOME").unwrap().trim()), "baza spoza kopii: {path:?}");
    let state = Arc::new(AppState::open(&path).unwrap());
    openrouter::save_fallback(&state, false, "openai").unwrap();
    let prompt = "Pracuj krok po kroku, jedno polecenie na jeden plik (nie łącz kilku plików w jednym poleceniu, nie używaj pętli). 1) Znajdź wszystkie pliki README w folderze roboczym i podfolderach. 2) Odczytaj każdy z nich osobnym poleceniem. 3) Dla każdego pliku z rozszerzeniem .rs policz linie osobnym poleceniem. 4) Na końcu podaj tabelę: dla README ścieżka względna i jedno zdanie o zawartości, dla plików .rs ścieżka względna i liczba linii. Użyj narzędzi, nie zgaduj.";
    println!("\n=== A/B: historia tekstowa vs natywna ===");
    for provider in providers {
        for rep in 1..=reps {
            for native in [false, true].into_iter().filter(|n| match std::env::var("LIVE_FORMATS").as_deref() { Ok("native") => *n, Ok("text") => !*n, _ => true }) {
                let folder = prepare_folder();
                let cwd = std::fs::canonicalize(folder.path()).unwrap().to_string_lossy().to_string();
                let mut settings = crate::autonomy::settings(&state).unwrap();
                settings.max_steps = 40; settings.max_minutes = 15; settings.max_cost_usd = 0.5;
                settings.native_history = native; settings.learning_mode = crate::autonomy::LearningMode::Off; settings.auto_resume = false;
                settings.auto_shell = true; settings.auto_diagnostics = true; settings.default_enabled = false;
                crate::autonomy::save_settings(&state, settings).unwrap();
                let conv = state.create_with_provider(provider.key()).unwrap()["id"].as_str().unwrap().to_string();
                state.with_db(|db| db.execute("UPDATE conversations SET mode='local',working_directory=?2 WHERE id=?1", rusqlite::params![conv, cwd])).unwrap();
                crate::autonomy::set_enabled(&state, &conv, true).unwrap();
                let started = std::time::Instant::now();
                let result = crate::core::send(state.clone(), conv.clone(), prompt.into(), true, cwd.clone()).await;
                let secs = started.elapsed().as_secs();
                let summary: Option<serde_json::Value> = state.with_db(|db| db.query_row("SELECT details_json,status FROM technical_logs WHERE category='autonomy' AND action='task_summary' AND conversation_id=?1 ORDER BY id DESC LIMIT 1",
                    [&conv], |r| Ok(serde_json::from_str::<serde_json::Value>(&r.get::<_, String>(0)?).unwrap_or_default()))).ok();
                let last: String = state.with_db(|db| db.query_row("SELECT content FROM messages WHERE conversation_id=?1 AND role='assistant' ORDER BY rowid DESC LIMIT 1", [&conv], |r| r.get(0))).unwrap_or_default();
                let cards: i64 = state.with_db(|db| db.query_row("SELECT count(*) FROM tool_runs WHERE conversation_id=?1", [&conv], |r| r.get(0))).unwrap_or(0);
                let readme_hits = ["docs/README.md", "docs/api/README.md", "tools/README.md", "tools/ci/README.md", "examples/README.md", "docs/guides/README.md", "docs/guides/advanced/README.md", "src/README.md", "tools/ci/jobs/README.md"].iter().filter(|p| last.contains(*p)).count();
                println!("[{}] powtórzenie {rep} format={} wynik={} czas={secs}s kart={cards} trafione_README={readme_hits}/9\n    podsumowanie={}\n    odpowiedź: {}",
                    provider.key(), if native { "natywny" } else { "tekstowy" }, if result.is_ok() { "ok" } else { "błąd" },
                    summary.map(|s| s.to_string()).unwrap_or_else(|| "brak".into()), last.chars().take(160).collect::<String>().replace('\n', " "));
                if let Err(error) = result { println!("    błąd tury: {}", error.chars().take(300).collect::<String>()); }
            }
        }
    }
}
