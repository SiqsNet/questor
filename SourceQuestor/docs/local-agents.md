# Agenty lokalne: Claude Code i Codex

Quaestor obsługuje dwa lokalne programy agentów. Dla każdej rozmowy wybierasz wykonawcę w polu **Dostawca AI**. Zadania delegowane również mogą korzystać z `claude_code` lub `codex`.

## Konfiguracja i pierwsze uruchomienie

1. Zainstaluj odpowiedni program i zaloguj się w jego terminalu: `claude /login` albo `codex login`.
2. W Quaestor otwórz **Ustawienia → Claude Code** albo **Ustawienia → Codex**. Formularze mają wspólną implementację i ten sam układ podstawowych pól.
3. Włącz integrację. Jeśli program nie jest wykrywany w PATH, podaj pełną ścieżkę do jego EXE (Codex z aplikacji desktopowej również zawiera CLI). Zapisz ustawienia i kliknij **Sprawdź**.
4. W rozmowie wybierz agenta i istniejący folder roboczy. Model Codexa może pozostać pusty — zostanie użyty model domyślny jego konfiguracji. Faktyczny model z odpowiedzi App Server jest zapisywany przy wiadomościach.

„Sprawdź” Codexa wykonuje handshake App Server i `account/read`; nie wysyła promptu do modelu. Sprawdzenie Claude Code zachowuje dotychczasowe zachowanie: krótki prompt testowy.

Quaestor nie kopiuje danych logowania. Codex korzysta z własnych poświadczeń i konfiguracji. Backend nie przekazuje mu kluczy API Quaestor z otoczenia procesu.

## Wspólne działanie

- Karty narzędzi mają ten sam wygląd i przyciski zatwierdzania/odrzucania. Różnią się nazwą wykonawcy i treścią propozycji. Zmiany plików Codexa pokazują ścieżki i diff.
- „Wykonuj zawsze” używa istniejącej wspólnej pauzy po 25 krokach. Pytania do użytkownika nie są automatycznie zatwierdzane — wymagają wybrania lub wpisania odpowiedzi.
- Podgląd pracy jest wspólnym komponentem: faza, czas, model, krok, transkrypt, surowy JSON, kopiowanie i zatrzymanie. Tekst Codexa pojawia się także przyrostowo.
- Enter podczas pracy agenta wysyła korektę do jego bieżącej sesji. Codex używa `turn/steer` z identyfikatorem aktualnej tury i potwierdza przyjęcie korekty.
- Zatrzymanie Codexa wysyła `turn/interrupt`, a po krótkim oczekiwaniu domyka proces App Server i jego potomków. Zakończenie, błąd, limit czasu i anulowanie czyszczą oczekujące karty, aby nie blokowały kolejnych wiadomości.
- Skille i referencje są dobierane przez wspólne `knowledge::for_turn`. Materiały i wnioski z debat zachowują zakres folderu.
- Udostępniony terminal lokalny/SSH działa przez istniejący most MCP Quaestor. Każde polecenie Codexa w tej sesji otrzymuje kartę zgody. Wyniki mostu przechodzą przez tę samą pseudonimizację co dla Claude Code.

## Zmiana wykonawcy i sesje

Wybór jest osobny dla każdej rozmowy. Zmieniaj wykonawcę po zakończeniu lub zatrzymaniu bieżącej pracy i rozpatrzeniu oczekujących kart. Pliki w folderze są wspólne, natywne sesje agentów pozostają niezależne (`claude_session_id` i `codex_thread_id`). Przy powrocie do Codexa aplikacja wznawia jego sesję przez `thread/resume`.

Przy zmianie wykonawcy Quaestor przekazuje ostatnie wiadomości jako oznaczoną historię, bez nadawania nowych uprawnień (do 16 wiadomości, do 1600 znaków każda). Nie jest to pełny eksport wewnętrznej pamięci drugiego agenta. W długich zadaniach warto przekazać jawne podsumowanie i kryteria ukończenia.

Rotacja jest ręczna — wyborem rozmowy lub adresata zlecenia. Nie dodano automatycznego przełączania po limitach ani równoczesnej edycji tych samych plików przez dwóch wykonawców.

## Różnice, które pozostają jawne

- Claude Code obsługuje limit kosztu na wiadomość. Codex App Server nie udostępnia równoważnego wiarygodnego limitu USD; Quaestor zapisuje raportowane tokeny, a brak kosztu pozostawia jako brak danych.
- Zgody Codexa zachowują semantykę jego piaskownicy. Tryb ręczny: `untrusted` i `workspace-write`; zaufane odczyty mogą działać bez karty. Tryb edycji: `on-request` i `workspace-write`. Tryb planowania: `never` i `read-only`, bez uruchamiania poleceń w udostępnionym terminalu Quaestor.
- Obsługiwane pytania serwera: zgody na polecenia i zmiany plików oraz `item/tool/requestUserInput`. Nieobsługiwane żądania (np. nowy rodzaj nadania uprawnień lub weryfikacja użytkownika) otrzymują błąd zamiast pozornej zgody.
- Codex jest wykonawcą, którego pracę mogą oceniać dotychczasowi uczestnicy debaty. Nie dodano Codexa jako uczestnika ani moderatora tekstowego. Jeśli wykonawcą jest Codex i nie wybrano moderatora, wynik i wnioski pisze uczestnik A.
- Własne narzędzia lokalnych agentów komunikują się z ich dostawcami poza mostem Quaestor. Pseudonimizacja Quaestor nie obejmuje całego ruchu ich natywnych narzędzi.

## Podstawa techniczna i powtarzalność

Wspólne typy zdarzeń i decyzji, kolejka zgód, walidacja odpowiedzi, sprzątanie kart oraz przekazywanie historii: `src-tauri/src/agent_runtime.rs`. Wspólny bufor podglądu: `claude_code_live.rs` (nazwa zachowana dla kompatybilności). Adaptery protokołów: `claude_code.rs` (stream-json) i `codex.rs` (App Server JSON-RPC po stdio).

Wspólne UI: `local_agent_settings.tsx`, `claude_code_card.tsx` (`LocalAgentCard`), `claude_code_live.tsx` (`LocalAgentLive`) i `local_agent_question.tsx`. Dotychczasowe eksporty komponentów Claude Code pozostają zgodne. Scenariusze `codex-ui-smoke.cjs` i `codex-live-smoke.cjs` wykorzystują to samo źródło testu co Claude Code.

Migracja 10 rozszerza listę dostawców o Codexa i dodaje `codex_thread_id`, zachowując istniejące rozmowy i sesje Claude Code. Nazwa techniczna programu, wersja 0.5.1, identyfikator i katalog danych pozostają te same.

Weryfikacja protokołu opiera się na schemacie wygenerowanym z lokalnego `codex-cli 0.169.0-alpha.11.1` oraz [dokumentacji App Server](https://learn.chatgpt.com/docs/app-server). Testy atrapy obejmują zgody, odmowy, korekty, wznowienie, pytania i anulowanie. Rzeczywisty test instalacji sprawdza tylko handshake i stan logowania; nie wykonuje płatnej tury agenta.

Budowanie Windows: `build.ps1`. Docelowy pakiet: `../Wydanie`. Zachowaj obok EXE cały `browser-runtime`.
