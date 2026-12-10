//! Narzędzia aplikacji dla procesu Claude Code uruchomionego przez aplikację (adapter `EXE --mcp --permission-task <id>`):
//! `ssh_status` i `ssh_run` — praca w sesji SSH udostępnionej w rozmowie zadania (dla zlecenia: w rozmowie nadrzędnej).
//! Wywołanie `ssh_run` wymaga zatwierdzonej w aplikacji karty zgody z tym samym poleceniem; zewnętrzni klienci MCP tych narzędzi nie widzą.
use crate::store::AppState;
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, Arc};

pub const SSH_STATUS: &str = "ssh_status";
pub const SSH_RUN: &str = "ssh_run";
/// Neutralne aliasy (od 13.11.2026): sesja może być lokalną powłoką, nie tylko SSH.
pub const TERMINAL_STATUS: &str = "terminal_status";
pub const TERMINAL_RUN: &str = "terminal_run";
/// Odczyt tekstu widocznego w udostępnionej sesji (logi, `tail -f`, wyniki poleceń); nie wykonuje niczego, więc nie wymaga karty zgody.
pub const TERMINAL_SCREEN: &str = "terminal_screen";
/// Pełne nazwy narzędzi uruchamiających po stronie Claude Code (w kartach zgód i transkrypcie).
pub const SSH_RUN_FULL: &str = "mcp__quaestor__ssh_run";
pub const TERMINAL_RUN_FULL: &str = "mcp__quaestor__terminal_run";
/// Wszystkie narzędzia aplikacji widoczne dla Claude Code (poza permission_prompt).
pub const NAMES: [&str; 9] = [SSH_STATUS, SSH_RUN, TERMINAL_STATUS, TERMINAL_RUN, TERMINAL_SCREEN,"search_library","load_skill","read_skill_file","read_reference"];

/// Dopisek do promptu systemowego Claude Code: jak korzystać z sesji SSH aplikacji.
pub const PROMPT_NOTE: &str = "Aplikacja Quaestor udostępnia narzędzia MCP serwera quaestor: terminal_status (czy użytkownik udostępnił w tej rozmowie sesję terminala: zdalną SSH albo lokalną powłokę bash/PowerShell; podaje rodzaj i składnię) i terminal_run (jedno polecenie w tej sesji; zwraca kod wyjścia i wynik). ssh_status i ssh_run to te same narzędzia pod dawnymi nazwami. Użytkownik chce widzieć Twoją pracę w konsoli: przed pierwszym poleceniem powłoki wywołaj terminal_status, a gdy sesja jest udostępniona, wykonuj w niej wszystkie polecenia powłoki przez terminal_run (zamiast własnego Bash i własnego ssh); Bez udostępnionej sesji SSH nie uruchamiaj własnego ssh, scp, sftp ani plink. Dla zdalnej pracy pokaż tylko proponowane polecenie w bloku kodu i zasugeruj Udostępnij agentowi. Własnego Bash używaj wyłącznie do pracy lokalnej, gdy sesji terminala nie ma albo polecenia nie da się w nim wykonać. Składnię dobierz do powłoki z terminal_status. W odpowiedziach tekstowych każde polecenie, skrypt, zawartość pliku i prompt do skopiowania podawaj w bloku kodu Markdown z językiem (```bash, ```powershell, ```markdown). Polecenia mają być nieinteraktywne, bez edytorów i pagerów (jedna linia albo skrypt wieloliniowy do 32 KB); terminal_screen zwraca tekst widoczny w udostępnionej sesji (logi, wynik poleceń, także uruchomionych przez użytkownika): używaj go, gdy użytkownik prosi o analizę tego, co widać na ekranie; stan powłoki (katalog, zmienne) może się zmieniać między wywołaniami. Każde polecenie zatwierdza użytkownik.";

pub fn specs() -> Vec<Value> {
    let mut specs=vec![
        json!({"name":SSH_STATUS,"description":"Sprawdza, czy w rozmowie tego zadania jest zalogowana sesja SSH udostępniona przez użytkownika.","inputSchema":{"type":"object","properties":{}}}),
        json!({"name":SSH_RUN,"description":"Wykonuje jedno nieinteraktywne polecenie powłoki POSIX w udostępnionej sesji SSH (serwer zdalny). Zwraca kod wyjścia i wynik. Wymaga zgody użytkownika.",
            "inputSchema":{"type":"object","properties":{"command":{"type":"string","description":"Jedna linia do 1800 bajtów albo skrypt wieloliniowy do 32 KB (zostanie przesłany jako plik i uruchomiony w osobnym procesie powłoki; cd i zmienne nie zmieniają sesji). Bez innych znaków sterujących."}},"required":["command"]}}),
        json!({"name":TERMINAL_STATUS,"description":"Sprawdza, czy w rozmowie tego zadania jest udostępniona sesja terminala (SSH albo lokalna powłoka) i jaka to powłoka.","inputSchema":{"type":"object","properties":{}}}),
        json!({"name":TERMINAL_RUN,"description":"Wykonuje jedno nieinteraktywne polecenie w udostępnionej sesji terminala (SSH albo lokalna powłoka bash/PowerShell; składnia jak podaje terminal_status). Zwraca kod wyjścia i wynik. Wymaga zgody użytkownika.",
            "inputSchema":{"type":"object","properties":{"command":{"type":"string","description":"Jedna linia do 1800 bajtów albo skrypt wieloliniowy do 32 KB (zostanie przesłany jako plik i uruchomiony w osobnym procesie powłoki; cd i zmienne nie zmieniają sesji). Bez innych znaków sterujących."}},"required":["command"]}}),
        json!({"name":TERMINAL_SCREEN,"description":"Zwraca tekst widoczny w udostępnionej sesji terminala: ostatnie linie z chwili udostępnienia i wszystko, co pojawiło się potem (logi, wynik poleceń, także tych uruchomionych przez użytkownika, np. tail -f). Nic nie wykonuje. Użyj, gdy użytkownik mówi o logach na ekranie albo prosi o analizę tego, co widać w terminalu.",
            "inputSchema":{"type":"object","properties":{"lines":{"type":"integer","minimum":1,"maximum":400,"description":"ile ostatnich linii zwrócić (domyślnie 120)"}}}}),
    ];
    specs.extend(crate::library_mcp::definitions());specs
}

fn text(body: String, is_error: bool) -> Value { json!({"content":[{"type":"text","text":body}],"isError":is_error}) }

/// Rozmowa, w której pokazujemy karty zadania i której sesji SSH używamy.
fn task_conversation(state: &AppState, task_id: &str) -> Result<String, String> {
    if !crate::agent_runtime::active(state, task_id) { return Err("To wywołanie nie pochodzi z zadania Claude Code uruchomionego przez aplikację.".into()); }
    state.with_read(|db| db.query_row("SELECT conversation_id FROM runtime_tasks WHERE id=?1 AND status IN ('running','steering','waiting_approval')", [task_id], |r| r.get::<_, String>(0)).optional())?
        .ok_or_else(|| "Zadanie Claude Code nie jest aktywne.".into())
}

/// Zatwierdzona (status `running`) karta Claude Code w rozmowie dla `ssh_run` z dokładnie tym poleceniem.
fn approved(state: &AppState, conv: &str, command: &str) -> Result<bool, String> {
    let scripts = state.with_read(|db| {
        let mut statement = db.prepare("SELECT script FROM tool_runs WHERE conversation_id=?1 AND kind IN ('claude_code_tool','codex_tool') AND status='running' ORDER BY created_at DESC LIMIT 20")?;
        let rows = statement.query_map([conv], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })?;
    Ok(scripts.iter().filter_map(|s| serde_json::from_str::<Value>(s).ok())
        .any(|card| (card["tool_name"] == SSH_RUN_FULL || card["tool_name"] == TERMINAL_RUN_FULL) && card["input"]["command"].as_str().map(|c| crate::pseudonyms::unmask(state, c)).as_deref() == Some(command)))
}

/// Narzędzia dla Claude Code: polecenie wraca z pseudonimów do prawdziwych wartości, a wynik dostaje pseudonimy.
pub async fn call(state: Arc<AppState>, task_id: &str, name: &str, mut args: Value) -> Result<Value, String> {
    if crate::library::NAMES.contains(&name) {
        crate::pseudonyms::unmask_value(&state,&mut args);
        let mut result=crate::library_mcp::call(state.clone(),task_id,name,args)?;
        crate::pseudonyms::mask_value(&state,&mut result);return Ok(result);
    }
    crate::pseudonyms::unmask_value(&state, &mut args);
    let codex = state.codex.active(task_id);
    if codex && matches!(name, SSH_RUN|TERMINAL_RUN) && crate::codex::config(&state)?.permission_mode=="plan" {
        return Ok(text("Tryb planowania Codexa nie uruchamia poleceń w udostępnionym terminalu. Użyj odczytów w piaskownicy albo zmień tryb zgód.".into(),true));
    }
    let external=crate::store::id();
    if codex && matches!(name, SSH_RUN|TERMINAL_RUN) {
        let raw=json!({"tool_name":if name==SSH_RUN {SSH_RUN_FULL}else{TERMINAL_RUN_FULL},"tool_use_id":external,"input":args});
        if !matches!(crate::agent_runtime::permission(state.clone(),task_id,"codex",raw).await?,crate::claude_code::Decision::Allow) {return Ok(text("Użytkownik odrzucił polecenie.".into(),true));}
    }
    let result = call_inner(state.clone(), task_id, name, args).await;
    if codex {let failed=result.as_ref().map(|v|v["isError"]==true).unwrap_or(true);let body=crate::store::redact(&format!("{:?}",result));let _=state.with_db(|db|db.execute("UPDATE tool_runs SET status=?2,stdout=?3 WHERE external_id=?1 AND kind='codex_tool' AND status='running'",rusqlite::params![external,if failed {"error"}else{"success"},body]));state.changed();}
    let mut result=result?;
    crate::pseudonyms::mask_value(&state, &mut result);
    Ok(result)
}

async fn call_inner(state: Arc<AppState>, task_id: &str, name: &str, args: Value) -> Result<Value, String> {
    let conv = task_conversation(&state, task_id)?;
    let shared = state.ssh_terminal.grant(&conv);
    match name {
        SSH_STATUS | TERMINAL_STATUS => Ok(text(match (shared.is_some(), state.ssh_terminal.shared_kind(&conv)) {
            (true, Some(kind)) => json!({"shared":true,"kind":if kind.local {"local"} else {"ssh"},"session":if kind.local { kind.label.as_str() } else { "zdalny serwer" },
                "syntax":if kind.shell == crate::ssh_protocol::Shell::PowerShell {"PowerShell"} else {"POSIX"},
                "hint":if kind.local {"Lokalna powłoka na komputerze użytkownika (nie serwer). Wykonuj polecenia przez terminal_run."} else {"Zdalny serwer SSH. Wykonuj polecenia przez terminal_run (np. najpierw: hostname; whoami)."}}).to_string(),
            _ => json!({"shared":false,"hint":"Brak udostępnionej sesji terminala. Poproś użytkownika, aby otworzył w tej rozmowie Terminal SSH albo Terminal lokalny i kliknął udostępnienie agentowi."}).to_string(),
        }, false)),
        TERMINAL_SCREEN => {
            if shared.is_none() {
                return Ok(text("Brak udostępnionej sesji terminala w tej rozmowie. Poproś użytkownika, aby kliknął Udostępnij agentowi.".into(), true));
            }
            let lines = args["lines"].as_u64().unwrap_or(crate::ssh_terminal::SCREEN_LINES as u64).clamp(1, 400) as usize;
            match state.ssh_terminal.screen(&conv, lines, crate::ssh_terminal::SCREEN_CHARS) {
                Some(screen) => Ok(text(crate::store::redact(&screen), false)),
                None => Ok(text("Ekran terminala jest pusty: od udostępnienia nic się nie wyświetliło.".into(), false)),
            }
        }
        SSH_RUN | TERMINAL_RUN => {
            let command = args["command"].as_str().unwrap_or_default().to_string();
            if command.trim().is_empty() { return Ok(text("Podaj polecenie w polu command.".into(), true)); }
            let Some(token) = shared else {
                return Ok(text("Brak udostępnionej sesji terminala w tej rozmowie. Nie próbuj własnego połączenia SSH. Pokaż proponowane polecenie w bloku kodu do skopiowania i zasugeruj Terminal → Udostępnij agentowi.".into(), true));
            };
            if !approved(&state, &conv, &command)? {
                let _ = state.log("warning", "ssh", "execution", "rejected", Some(&conv), json!({"task_id": task_id, "agent": "claude_code"}), "Odrzucono polecenie SSH Claude Code bez zatwierdzonej karty");
                return Ok(text("Polecenie nie ma zatwierdzonej karty zgody w aplikacji, więc nie zostało wykonane.".into(), true));
            }
            let timeout = state.settings()?.timeout_seconds;
            let _ = state.log("info", "ssh", "execution", "started", Some(&conv), json!({"task_id": task_id, "agent": "claude_code"}), "Claude Code wykonuje polecenie w sesji SSH");
            let output = state.ssh_terminal.run(&conv, &token, &command, timeout, Arc::new(AtomicBool::new(false))).await;
            match output {
                Ok(output) => {
                    let _ = state.log(if output.status == "success" { "info" } else { "error" }, "ssh", "execution", &output.status, Some(&conv),
                        json!({"task_id": task_id, "agent": "claude_code", "exit_code": output.exit_code, "duration_ms": output.duration_ms}), "Zakończono polecenie SSH Claude Code");
                    let mut body = format!("status: {}\nexit_code: {}\n", output.status, output.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "brak".into()));
                    if !output.stdout.is_empty() { body.push_str("--- wynik ---\n"); body.push_str(&output.stdout); }
                    if !output.stderr.is_empty() { body.push_str("\n--- stderr ---\n"); body.push_str(&output.stderr); }
                    Ok(text(crate::store::redact(&body), output.status != "success"))
                }
                Err(error) => {
                    let _ = state.log("error", "ssh", "execution", "error", Some(&conv), json!({"task_id": task_id, "agent": "claude_code"}), &error);
                    Ok(text(crate::store::redact(&error), true))
                }
            }
        }
        _ => Err("Nieznane narzędzie aplikacji.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{id, now};
    use rusqlite::params;

    #[test]
    fn ssh_run_requires_an_approved_card_with_the_same_command() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(&dir.path().join("t.sqlite3")).unwrap();
        let conv = state.create().unwrap()["id"].as_str().unwrap().to_string();
        let msg = state.append(&conv, "assistant", "x", "success").unwrap();
        let card = json!({"tool_name": SSH_RUN_FULL, "input": {"command": "docker ps -a"}, "tool_use_id": "tu1"}).to_string();
        let insert = |status: &str| state.with_db(|db| db.execute("INSERT INTO tool_runs(id,message_id,conversation_id,explanation,script,working_directory,status,step,created_at,kind) VALUES(?1,?2,?3,'e',?4,'',?5,1,?6,'claude_code_tool')",
            params![id(), msg, conv, card, status, now()])).unwrap();
        insert("pending_approval");
        assert!(!approved(&state, &conv, "docker ps -a").unwrap(), "karta czekająca na zgodę nie wystarcza");
        insert("running");
        assert!(approved(&state, &conv, "docker ps -a").unwrap());
        assert!(!approved(&state, &conv, "docker rm -f owncloud").unwrap(), "inne polecenie niż zatwierdzone");
    }

    #[tokio::test]
    async fn tools_refuse_calls_outside_an_active_task() {
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(AppState::open(&dir.path().join("t.sqlite3")).unwrap());
        let error = call(state, "nieznane", SSH_RUN, json!({"command":"id"})).await.unwrap_err();
        assert!(error.contains("nie pochodzi z zadania"), "{error}");
        assert_eq!(specs().iter().map(|s| s["name"].as_str().unwrap()).collect::<Vec<_>>(), [SSH_STATUS, SSH_RUN, TERMINAL_STATUS, TERMINAL_RUN, TERMINAL_SCREEN,"search_library","load_skill","read_skill_file","read_reference"]);
    }
}
