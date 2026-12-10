# API Quaestor: MCP, CLI, import i eksport konfiguracji

API działa, gdy aplikacja jest uruchomiona na Twoim koncie. Każde wywołanie trafia przez lokalny, szyfrowany kanał (named pipe + plik `mcp-bridge.dpapi`) do działającego okna, a zmiany od razu widać w GUI. Z API może korzystać każdy program uruchomiony na tym samym koncie użytkownika. Innym kontom i innym komputerom kanał jest niedostępny.

## Trzy sposoby dostępu

| Sposób | Dla kogo | Jak |
|---|---|---|
| **MCP** | Claude Desktop, Claude Code, inne klienty MCP | serwer STDIO: `Quaestor.exe --mcp` (gotowy JSON skopiujesz w Ustawienia → Sesje MCP) |
| **CLI** | skrypty PowerShell, harmonogram zadań, CI | `Quaestor.exe --api <narzędzie> [argumenty]` |
| **GUI** | użytkownik | Ustawienia → **API i transfer** |

### Konfiguracja klienta MCP

```json
{ "mcpServers": { "Quaestor": { "command": "C:\\Programy\\Quaestor\\Quaestor.exe", "args": ["--mcp"] } } }
```

Claude Code: `claude mcp add Quaestor -- "C:\Programy\Quaestor\Quaestor.exe" --mcp`

### CLI

```powershell
$exe = "C:\Programy\Quaestor\Quaestor.exe"
& $exe --api list | Out-String                                   # lista narzędzi ze schematami
& $exe --api get_settings | ConvertFrom-Json
& $exe --api save_prompt '{"title":"Raport","content":"Podsumuj dzień"}'
& $exe --api export_config '{"path":"C:\\Temp\\konfiguracja.json"}'
& $exe --api import_config '{"path":"C:\\Temp\\konfiguracja.json","dry_run":true}'
Get-Content args.json | & $exe --api import_config -             # argumenty ze stdin
& $exe --api update_settings "@C:\Temp\zmiana.json"              # argumenty z pliku
```

- Wynik to JSON na standardowym wyjściu. Kod wyjścia: 0 = sukces, 1 = błąd (`{"error":"…"}`).
- EXE nie ma okna konsoli, więc w `cmd.exe` przekieruj wynik (`> wynik.json`) albo wołaj z PowerShell przez `&` i potok.
- Jedno wywołanie (argumenty i odpowiedź) mieści się w 2 MB. Duże pakiety przekazuj przez `path`.

## Narzędzia

Narzędzia oznaczone **zapis** wymagają włączonego przełącznika *Zmiany przez API* (Ustawienia → API i transfer, domyślnie włączony). Przy ustawieniu *Tylko odczyt* działają narzędzia odczytu i podgląd importu (`dry_run`).

| Narzędzie | Zapis | Argumenty | Opis |
|---|---|---|---|
| `api_info` | | – | wersja, sekcje pakietu, stan zapisu, lista narzędzi |
| `proxy_health` | | – | stan Claude Proxy |
| `list_chats` | | `search?`, `limit?` | aktywne rozmowy |
| `create_chat` | | `provider?` | nowa rozmowa |
| `read_chat` | | `conversation_id`, `limit?` | ostatnie wiadomości |
| `send_prompt` | | `conversation_id`, `prompt` | wysyła prompt (płatne), zwraca odpowiedź |
| `token_usage` | | `conversation_id?` | zużycie tokenów |
| `update_chat` | ✔ | `conversation_id`, `title?`, `pinned?`, `archived?` | zmiana rozmowy |
| `get_settings` | | – | ustawienia, dostawcy (modele, obecność kluczy), fallback |
| `update_settings` | ✔ | `proxy_url?`, `theme?`, `shell?`, `timeout_seconds?`, `retention_days?`, `default_working_directory?`, `proxy_enabled?` | zmienia tylko podane pola |
| `update_providers` | ✔ | `openrouter_model?`, `openai_model?`, `fallback_enabled?`, `fallback_first?` | modele i fallback |
| `list_prompts` / `save_prompt` / `delete_prompt` | – / ✔ / ✔ | `search?` / `id?`, `title`, `content` / `id` | biblioteka promptów |
| `list_ssh_profiles` / `save_ssh_profile` / `delete_ssh_profile` | – / ✔ / ✔ | – / `id?`, `name`, `group`, `target`, `password?`, `username?`, `port?`, `host_key?` / `id` | profile SSH bez haseł |
| `list_mcp_servers` | | – | zewnętrzne serwery MCP bez tokenów |
| `list_jobs` / `save_job` / `delete_job` | – / ✔ / ✔ | – / `id?`, `title`, `prompt`, `scheduled_at`, `recurrence` (`once`/`daily`/`weekly`/`cron`), `enabled`, `cron_expr?` / `id` | harmonogram; ta ścieżka nigdy nie włącza uruchamiania automatycznego, folderu ani dostawcy, a zmiana treści zadania automatycznego wyłącza jego automat |
| `list_documents` / `toggle_document` | – / ✔ | – / `id`, `enabled` | skille i referencje |
| `list_project_memory` | | `folder` | aliasy SSH zapamiętane dla folderu (notatki projektu: `list_memory`) |
| `list_memory` / `read_memory` | – | `scope?` (`all`/`global`/`project`), `status?` (`all`/`active`/`draft`) / `id` (początek ≥ 6 znaków) | pamięć długoterminowa: lista bez treści i pełny wpis |
| `save_memory` | ✔ | `scope`, `kind`, `title`, `summary?`, `content`, `folder?` (wymagany dla `project`) | zapisuje **wyłącznie szkic** do zatwierdzenia w widoku Pamięć; nie tworzy aktywnych wpisów i nie nadpisuje zatwierdzonych |
| `delete_memory` | ✔ | `id` | usuwa wpis (aktywny albo szkic); zatwierdzanie szkiców jest tylko w GUI |
| `read_skill` | | `name`, `path?`, `offset?` | treść włączonego skilla (bez frontmattera) z listą plików towarzyszących, stronami po ok. 26 000 znaków JSON (`next_offset`); działa także dla skilli „tylko użytkownik” i nie zapisuje użycia |
| `cron_preview` | | `expression`, `count?` (1–10) | najbliższe terminy wyrażenia cron albo powód odrzucenia |
| `export_config` | | `sections?`, `path?`, `overwrite?` | pakiet konfiguracji (inline do ok. 1,8 MB albo do pliku) |
| `import_config` | ✔ | `path` albo `bundle`, `sections?`, `mode?`, `dry_run?` | import pakietu |

Czego API celowo **nie robi**:
- nie zatwierdza szkiców pamięci i nie włącza uruchamiania automatycznego zadań (to bramki człowieka, tylko w GUI);
- nie odczytuje i nie przyjmuje sekretów (token proxy, klucze API, hasła SSH, Bearer MCP); wpisujesz je w GUI;
- nie włącza wykonywania PowerShell bez zatwierdzania (`auto_approve_powershell` przez API można tylko wyłączyć);
- nie zatwierdza akcji agenta (PowerShell, SSH, przeglądarka). To zostaje w GUI.

## Pakiet konfiguracji

Plik JSON, format `Quaestor.config`, wersja 1. Przykład:

```json
{
  "format": "Quaestor.config", "version": 1, "app_version": "0.5.1",
  "exported_at": "2026-11-12T16:00:00.000Z", "secrets_included": false,
  "sections": ["settings", "prompts"],
  "settings": { "proxy_url": "https://proxy.example", "theme": "dark", "shell": "auto", "timeout_seconds": 60,
                "retention_days": 30,
                "default_working_directory": "", "proxy_enabled": true, "auto_approve_powershell": false },
  "prompts": [ { "title": "Raport dzienny", "content": "Podsumuj dzień" } ]
}
```

| Sekcja | Zawartość | Dopasowanie przy imporcie |
|---|---|---|
| `settings` | ustawienia ogólne, `proxy_enabled`, `auto_approve_powershell` | – (nadpisuje podane pola) |
| `autonomy` | ustawienia trybu autonomicznego (budżet, limity, zgody, kompresja, autonauka, wznawianie); pola pominięte zostają bez zmian. Przez API/CLI można je tylko zaostrzyć: nie da się włączyć trybu domyślnie, zgód na powłokę/SSH/przeglądarkę/diagnostykę ani wznawiania, wyłączyć pytań o polecenia destrukcyjne ani podnieść budżetu (pominięte pola trafiają do ostrzeżeń raportu) | – (nadpisuje podane pola) |
| `providers` | `openrouter.model`, `openai.model`, `fallback` | – |
| `ssh_profiles` | `name`, `group`, `target`, `password`, `username`, `port`, `host_key` | grupa + nazwa |
| `mcp_servers` | `name`, `transport`, `target`, `args`, `token_required`, `args_redacted` | nazwa |
| `prompts` | `title`, `content` | tytuł |
| `jobs` | `title`, `prompt`, `scheduled_at`, `recurrence` (`once`/`daily`/`weekly`/`cron`), `cron_expr`, `enabled` | tytuł. Automat, folder pracy i dostawca zadania nie są w pakiecie (ustawia je tylko GUI) |
| `documents` | `title`, `kind` (`skill`/`reference`), `source_path`, `content`, `enabled`, `always`, `status` (`''`/`unconfirmed`/`confirmed`, wnioski z debat), `scope` (folder wniosku) | `source_path` |
| `project_memory` | `folder`, `kind` (`ssh`; starsze pakiety mogą mieć `note`, import kieruje ją do pamięci długoterminowej), `title`, `content` | folder + typ + tytuł |
| `memory` | `scope` (`global`/`project`), `folder`, `kind` (`user`/`feedback`/`fact`/`reference`), `title`, `summary`, `content`, `status` (`active`/`draft`) | zakres + folder + tytuł (bez wielkości liter ASCII). Zawsze scalana, `replace` niczego nie usuwa. Przez most MCP/CLI wpisy trafiają wyłącznie jako szkice do zatwierdzenia w widoku Pamięć i nie nadpisują zatwierdzonych; wpis projektowy z folderem, którego nie ma na tym komputerze, jest pomijany z ostrzeżeniem |

Nazwy sekcji w argumencie `sections`: dowolne z tabeli, `all` (domyślnie) albo `profiles` (= `ssh_profiles` + `mcp_servers`). Dopasowanie nie rozróżnia wielkości liter.

Tryby importu:
- `merge` (domyślnie): dodaje nowe elementy i aktualizuje dopasowane. Niczego nie usuwa.
- `replace`: jak `merge`, a dodatkowo usuwa elementy list, których nie ma w pakiecie. Pamięć projektu zawsze jest scalana.
- `dry_run: true`: zwraca plan (`created`/`updated`/`removed` dla każdej sekcji) bez zmian w bazie.

Wynik importu zawiera `sections` (raport na sekcję z błędami i ostrzeżeniami), `totals` i `needs_secrets`, czyli listę miejsc, w których trzeba wpisać hasło lub token. Błąd jednego elementu nie przerywa importu pozostałych.

Uwagi:
- Argumenty serwerów MCP STDIO przy eksporcie przechodzą przez maskowanie sekretów. Jeśli coś zamaskowano, pozycja ma `args_redacted: true`, a import pokazuje ostrzeżenie.
- Serwer STDIO zaimportuje się tylko wtedy, gdy wskazany EXE istnieje na docelowym komputerze. Wpisy pamięci projektu i domyślny folder roboczy wymagają istniejących folderów.
- Zmiana `proxy_url` usuwa zapisany token proxy.
- **Przenoszenie całej wiedzy na inny komputer:** Ustawienia → Eksport i import konfiguracji → „Eksportuj” (domyślnie zaznaczone są wszystkie sekcje: profile SSH, skille i referencje razem z wnioskami z debat, pamięć długoterminowa, pamięć projektu, prompty, zadania, ustawienia, wtyczki) i na nowym komputerze „Importuj” (podgląd bez zapisu, potem scalanie). Skille przenoszą się razem z plikami towarzyszącymi (zostają przypięte do skilla po `source_path`) i flagą „zawsze dołączaj”, wnioski z debat ze statusem i zakresem. Profile SSH przenoszą się **bez haseł** (po imporcie trzeba je wpisać, lista w `needs_secrets`) i bez ścieżki klucza prywatnego. Z mostu MCP/CLI materiał nie dostaje `always` i nie może być „potwierdzony”. Historia rozmów i sekrety nie wchodzą do pakietu; pełna kopia bazy to osobna funkcja poniżej.
- **Sejf poświadczeń** (Ustawienia → Sejf poświadczeń) nie wchodzi do pakietu konfiguracji ani do narzędzi MCP/CLI: API nie odczytuje, nie zapisuje i nie eksportuje sekretów z sejfu.
- Pełna kopia bazy razem z sekretami DPAPI (dla tego samego konta) to osobna funkcja: Ustawienia → Logi i dane → Kopie i eksport bazy.

## Biblioteka i czyszczenie kontekstu (23.11.2026)

Agent w pracy z narzędziami ma operacje diagnostics `search_library(query,offset)` i `read_reference(id,offset)`. To odczyt włączonych snapshotów w zakresie rozmowy; katalog po 10 pozycji, referencje po 4000 znaków. Nie są osobnymi narzędziami zewnętrznego MCP. Komenda Tauri `clear_chat(id)` jest dostępna wyłącznie w GUI za potwierdzeniem, bez MCP/CLI. [Instrukcja](biblioteka-kontekst.md).
