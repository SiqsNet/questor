# Architektura i przepływ danych

## Warstwy aplikacji

React i TypeScript renderują okno. Vite przygotowuje frontend. Wywołania Tauri IPC trafiają do backendu Rust, który zarządza bazą, zadaniami, dostawcami i narzędziami. SQLite jest lokalnym magazynem danych. Frontend nie jest samodzielną aplikacją WWW; w przeglądarce można testować go z atrapami IPC.

| Warstwa | Odpowiedzialność | Obszar źródeł |
| --- | --- | --- |
| Interfejs | Rozmowy, nawigacja, formularze, karty, terminal | `src/` |
| Tura i zgody | Dobór kontekstu, propozycje, decyzje, wykonanie | `core.rs`, `autonomy.rs`, `auto_approve.rs` |
| Dostawcy | API, protokoły, limity, fallback | `openrouter.rs`, `reliability.rs` |
| Agenci lokalni | Proces Claude Code, Codex App Server, zgody i sesje | `claude_code.rs`, `codex.rs`, `agent_runtime.rs` |
| Wiedza | Biblioteka, skille, pamięć, budżet i kompresja | `knowledge.rs`, `skills.rs`, `memory.rs`, `context_budget.rs`, `task_state.rs` |
| Narzędzia | Powłoka, terminal, HTTP, przeglądarka | `runner.rs`, `ssh_terminal.rs`, `http_tool.rs`, `browser.rs` |
| Zadania | Cel, postęp, zdarzenia, podzadania, harmonogram | `task_contract.rs`, `task_runtime.rs`, `task_events.rs`, `jobs.rs` |
| Dane | SQLite, migracje, kopie, koszty | `store.rs`, `migrations.rs`, `backup.rs`, `pricing.rs` |
| Integracje | Serwer i klient MCP, import/eksport | `mcp.rs`, `mcp_client.rs`, `app_api.rs` |

Nazwy plików są względem `ClaudeProxyTauri/src-tauri/src/`, poza frontendem.

## Przebieg zadania wbudowanego agenta

1. Użytkownik wybiera rozmowę, dostawcę, tryb i folder albo udostępnioną sesję.
2. Aplikacja składa kontekst z celem, ograniczeniami użytkownika, historią, materiałami i schematami narzędzi, w ramach budżetu.
3. Dostawca zwraca odpowiedź lub propozycję narzędzia. Backend sprawdza kontrakt, kompletność i dostępność narzędzia.
4. Polityka decyduje, czy potrzebna jest zgoda użytkownika. Przed wykonaniem widoczna jest karta działania.
5. Narzędzie zwraca wynik. Baza przechowuje zapis, a zadanie aktualizuje postęp i zdarzenia.
6. Agent kontynuuje do odpowiedzi końcowej, zatrzymania, oczekiwania na zgodę, błędu lub limitu.

Niekompletna odpowiedź zawierająca urwane polecenie nie jest wykonywana. Ponowienia i fallback są ograniczone; nie są gwarancją ukończenia. Dostawcy mogą naliczyć zużycie także za nieudaną lub anulowaną próbę.

## Inne ścieżki wykonania

Claude Code i Codex uruchamiane są jako osobne lokalne programy. Korzystają z własnych sesji i poświadczeń. Quaestor obsługuje ich zdarzenia, podgląd pracy i interakcje z użytkownikiem. Nie należy przypisywać tym integracjom wszystkich ustawień wewnętrznej pętli agenta Quaestora.

Harmonogram i analizy w tle mają własny cykl życia. Zatrzymanie lub zamknięcie aplikacji może przerwać pracę. Wznowienie zależy od rodzaju zadania, ustawień, wieku i stanu zgód.

## Kontekst a trwałe dane

Historia w SQLite i kontekst wysyłany do modelu to różne rzeczy. Trwały zapis może zawierać więcej danych niż bieżące okno modelu. Starsze fragmenty są kompresowane albo zastępowane skrótami; duże wyniki mogą wymagać odczytu stron. Biblioteka zawiera indeks i odczyt na żądanie, a nie bezwarunkowe wklejanie każdego pliku.

Zwiększenie budżetu wejścia nie zwiększa automatycznie limitu wyjścia. Osobno ustawiane są rezerwa pierwszej odpowiedzi, większego ponowienia, biblioteka i czas pojedynczego wywołania.

## Różnice platform

Windows korzysta z WebView2, DPAPI, ConPTY i named pipe. Linux korzysta z WebKitGTK, PTY, gniazda Unix i lokalnego pliku klucza do szyfrowania sekretów. Powłoki i wymagania systemowe różnią się. OCR obrazów w ścieżce AI Proxy jest funkcją Windows; nie należy deklarować pełnej zgodności platform.

## Aktualizacje Windows portable

Niezależny serwis sprawdza HTTPS, weryfikuje podpis Ed25519 manifestu oraz SHA256 plików i pobiera tylko zmienione pozycje. Instalacja wymaga zakończenia pracy i zamknięcia połączonych terminali. Zaufany lokalny pomocnik tworzy kopie, podmienia pliki i czeka na potwierdzenie backendu oraz Reacta; przy błędzie wycofuje zmianę. Klucz prywatny wydawcy pozostaje poza źródłami. Linux korzysta z aktualizacji pakietu systemowego. Publiczny kanał wymaga wcześniejszego wgrania podpisanych plików na hosting.
