# Claude Code w Quaestor

Od 12.11.2026 (wersja 0.5.1, bez podbijania numeru) aplikacja potrafi uruchomić Claude Code zainstalowany na tym samym komputerze. Działa to na Windows i na Linuksie. Claude Code przydaje się na dwa sposoby:

1. **Jako dostawca rozmowy.** Piszesz do Claude Code w zwykłym oknie czatu, a on pracuje na plikach w folderze roboczym rozmowy.
2. **Jako wykonawca zleceń.** Model prowadzący rozmowę (Claude Proxy, OpenAI albo OpenRouter) może zlecić zadanie Claude Code albo innemu modelowi. Wynik wraca do rozmowy, kiedy zlecenie się skończy.

Każde działanie Claude Code, które coś zmienia albo uruchamia, zatwierdzasz w aplikacji. Claude Code nie pyta o nic w terminalu.

## Przygotowanie

1. Zainstaluj Claude Code (https://code.claude.com) i zaloguj się w terminalu: `claude /login`. Aplikacja korzysta z tego logowania. Nie przechowuje poświadczeń Claude Code i nie przekazuje mu kluczy API (zmienne `ANTHROPIC_*` są usuwane ze środowiska procesu).
2. Otwórz **Ustawienia → Claude Code** i zaznacz **Włącz integrację z Claude Code**.
3. Kliknij **Sprawdź**. Aplikacja uruchomi `claude --version` i krótkie zapytanie testowe, a potem pokaże ścieżkę programu, wersję, stan logowania i model. Test kosztuje kilka groszy.

Jeśli programu nie udało się znaleźć, wpisz pełną ścieżkę w polu **Ścieżka do programu claude**. Puste pole oznacza wyszukiwanie w `PATH` i w typowych miejscach:
- Linux: `~/.local/bin/claude`, `~/.claude/local/claude`, `~/.npm-global/bin/claude`, `/usr/local/bin/claude`, `/usr/bin/claude`;
- Windows: `claude.exe` / `claude.cmd` w `PATH`, `%USERPROFILE%\.local\bin`, `%USERPROFILE%\.claude\local`, `%APPDATA%\npm\claude.cmd`.

## Ustawienia

| Pole | Znaczenie | Domyślnie |
|---|---|---|
| Platforma | Automatycznie, Windows albo Linux. Decyduje o ścieżkach wyszukiwania i sposobie uruchomienia. | Automatycznie |
| Ścieżka do programu claude | Pełna ścieżka albo puste pole (wyszukiwanie). | puste |
| Model | Alias (`opus`, `sonnet`, `haiku`) albo pełna nazwa modelu. | `claude-opus-5-5` |
| Effort | `low`, `medium`, `high`, `xhigh`, `max`. | `high` |
| Zgody | **Każde działanie przez aplikację** (zalecane), **Edycje plików w folderze bez pytania** albo **Tylko plan, bez zmian w plikach**. | każde działanie |
| Dozwolone narzędzia | Lista nazw narzędzi Claude Code rozdzielona spacjami, np. `Read Edit Write Bash Glob Grep`. Puste = wszystkie. | puste |
| Dodatkowe foldery | Pełne ścieżki, po jednej w wierszu. Claude Code dostaje do nich dostęp obok folderu roboczego. | brak |
| Limit kosztu na wiadomość (USD) | Claude Code przerywa pracę po przekroczeniu. Liczony osobno dla każdej wiadomości. | 5 |
| Limit czasu (minuty) | 1–240. Po przekroczeniu proces jest zabijany, a zadanie oznaczone jako przerwane. | 30 |
| Dopisek do promptu systemowego | Tekst dołączany do instrukcji Claude Code. | puste |

Claude Code wczytuje też własne ustawienia i hooki z `~/.claude`, także w trybie uruchamianym przez aplikację.

## Rozmowa z Claude Code

1. Utwórz rozmowę i w selektorze dostawcy wybierz **Claude Code**. Opcja pojawia się dopiero po włączeniu integracji.
2. Wskaż folder roboczy. Bez niego wiadomości nie da się wysłać. Przełącznik Czat/Praca lokalna jest przy tym dostawcy ukryty, bo Claude Code zawsze pracuje lokalnie.
3. Wyślij wiadomość. W rozmowie pojawiają się kolejne wypowiedzi Claude Code, karty zgód z wynikami i odpowiedź końcowa.

Kolejne wiadomości w tej samej rozmowie wznawiają tę samą sesję Claude Code (`--resume`), więc Claude Code pamięta wcześniejszy kontekst.

**Korekta w trakcie pracy.** Gdy Claude Code jeszcze pracuje, wpisz wiadomość i naciśnij Enter. Trafi do niego od razu jako korekta, bez czekania w kolejce. **Zatrzymaj** kończy proces Claude Code razem z procesami potomnymi. Zmian już wykonanych nie cofa.

Obrazy dołączone do wiadomości idą do Claude Code bezpośrednio, bez OCR.

Automatyczne przełączanie na zapasowego dostawcę nie działają dla Claude Code.

## Podgląd pracy na żywo

Od 13.11.2026 widać, co Claude Code robi w danej chwili. Przy karcie zlecenia (gdy wykonawcą jest Claude Code) i pod wiadomościami w rozmowie z dostawcą Claude Code pojawia się pasek:

- **spinner i faza**: uruchamianie, połączono, myśli, wykonuje narzędzie, **czeka na Twoją zgodę**, zakończył pracę, błąd, zatrzymano;
- **czas pracy, numer kroku, model**, a po zakończeniu koszt;
- **„teraz:”** z bieżącym narzędziem i jego argumentem, np. `Bash docker ps -a`;
- **„brak sygnału od N s”**, gdy przez ponad 60 s z procesu nie przyszła żadna linia (zwykle model długo myśli, ale tak widać też zawieszenie);
- **Zatrzymaj** przy zleceniach.

Pod paskiem jest **Podgląd pracy**. Rozwijasz go i zwijasz kliknięciem; strzałka i napis „rozwiń”/„zwiń” pokazują stan. Ma dwie zakładki:
- **Rozmowa**: wypowiedzi Claude Code, wywołania narzędzi z argumentami, wyniki narzędzi i komunikaty, odświeżane co sekundę;
- **JSON**: surowe linie `stream-json` z procesu (ostatnie 1000, sekrety zamaskowane) z przyciskiem Kopiuj.

**Otwórz rozmowę roboczą** przenosi do pełnej, zarchiwizowanej rozmowy zlecenia. Podgląd i JSON są trzymane w pamięci, więc znikają po zamknięciu aplikacji. Trwałe zostają rozmowa robocza, oś czasu w panelu Zadania AI (teraz z fragmentami wypowiedzi, narzędziami, wynikami i kosztem) oraz logi.

## Karty zgód

Gdy Claude Code chce coś zrobić (uruchomić polecenie, zapisać albo zmienić plik), w rozmowie pojawia się karta **Claude Code · <narzędzie>** ze statusem **Czeka na zgodę**. Karta pokazuje:
- dla `Bash`: polecenie;
- dla `Edit`, `Write`, `MultiEdit`, `NotebookEdit`: ścieżkę pliku i zmianę (stary i nowy fragment albo treść);
- dla innych narzędzi: argumenty w JSON.

Przyciski:
- **Wykonaj** zezwala na to jedno działanie;
- **Wykonaj zawsze** włącza automatyczne zatwierdzanie;
- **Odrzuć** odmawia; możesz wpisać powód, który Claude Code dostanie jako wyjaśnienie.

Odczyt plików w folderze roboczym (`Read`, `Glob`, `Grep`) Claude Code wykonuje bez pytania, niezależnie od trybu zgód.

**Wykonuj zawsze** działa tak jak w Pracy lokalnej i ma ten sam licznik: po 25 automatycznie zatwierdzonych krokach (łącznie PowerShell/bash i Claude Code) aplikacja robi pauzę i czeka na Twoją zgodę.

Jeśli zatrzymasz zadanie albo proces padnie, gdy karta czeka na zgodę, karta przechodzi w stan **Przerwane**, a Claude Code dostaje odmowę.

## Praca na serwerze przez SSH

Od 13.11.2026 Claude Code może pracować w Twojej zalogowanej sesji SSH, tak jak agent lokalny:

1. W rozmowie z dostawcą Claude Code kliknij **Terminal SSH**, zaloguj się (także zapisanym hasłem z profilu) i udostępnij sesję agentowi.
2. Claude Code dostaje od aplikacji narzędzia `terminal_status` (czy sesja jest udostępniona i jaka to powłoka) i `terminal_run` (jedno polecenie w tej sesji, wynik z kodem wyjścia); `ssh_status`/`ssh_run` to te same narzędzia pod dawnymi nazwami. Działa to także z **Terminalem lokalnym** (bash albo PowerShell na tym komputerze). Informacja o narzędziach jest dopisywana do jego instrukcji.
3. Każde polecenie pojawia się na karcie **Claude Code · SSH (udostępniona sesja)** z treścią polecenia. „Wykonaj zawsze” działa jak przy innych kartach.

Aplikacja wykona polecenie tylko wtedy, gdy w rozmowie jest zatwierdzona karta z dokładnie tym poleceniem. Jest to zabezpieczenie na wypadek, gdyby własne ustawienia Claude Code (`~/.claude`) dopuszczały narzędzia MCP bez pytania. Zewnętrzni klienci MCP tych narzędzi nie widzą. Przy zleceniu Claude Code korzysta z sesji SSH rozmowy, z której wyszło zlecenie.

## Zlecenia (delegowanie)

Model prowadzący rozmowę może zaproponować zlecenie. Wtedy w rozmowie pojawia się karta **Zlecenie dla: <agent>** z treścią zadania, folderem i kontekstem. Agentem może być:
- **Claude Code**, gdy integracja jest włączona. Pracuje na plikach w folderze zlecenia.
- **OpenAI** albo **OpenRouter**, gdy mają zapisany klucz i model. Analizują przekazany materiał.

Zlecenia proponuje Claude Proxy (w trybie Czat i Praca lokalna) oraz OpenAI i OpenRouter w trybie Praca lokalna.

Po kliknięciu **Zleć** zadanie startuje w tle w osobnej, zarchiwizowanej rozmowie roboczej. Karty zgód Claude Code ze zlecenia pojawiają się w rozmowie, z której zlecenie wyszło, więc zatwierdzasz je tam, gdzie pracujesz. Po zakończeniu do tej rozmowy trafia wiadomość **Wynik zlecenia (…)**. Wynik jest skracany do 24 KB, a tokeny w nim maskowane. Pełna treść zostaje w rozmowie roboczej.

Zlecenie widać w panelu **Zadania AI** jako „Zlecenie · Claude Code · 0,12 USD”. Przycisk **Zatrzymaj** w panelu kończy zlecenie i zabija proces Claude Code.

## Limity

- Najwyżej 2 procesy Claude Code naraz, 1 na rozmowę.
- Kolejka zadań w tle (zlecenia i analizy) ma wspólny limit 12.
- Zlecenie Claude Code nie może samo zlecać dalej.
- Treść zlecenia do 20 000 znaków, kontekst do 20 000 znaków.

## Koszty

Koszt każdej wiadomości Claude Code trafia do **Statystyk AI** jako dostawca `claude_code`. Koszt zlecenia widać też w panelu Zadania AI. Limit USD z ustawień pilnuje sam Claude Code i dotyczy jednej wiadomości (przy wznowieniu sesji liczy się od nowa).

## Claude Code w debacie (od 13.11.2026)

Claude Code może być uczestnikiem albo moderatorem debaty dostawców AI, a także wykonawcą, którego pracę debata ocenia (wymaga co najmniej jednej karty `claude_code_tool` w turze).

- Jako uczestnik, moderator i autor wyniku Claude Code działa **bez narzędzi i bez MCP**: `claude -p … --tools "" --max-turns 1`, bez `--mcp-config`, `--permission-prompt-tool` i dopisku do promptu, w katalogu domowym, z limitem czasu do 10 min. Nie tworzy kart. Odczyty stanu zleca jak inni uczestnicy — przez stanowisko „potrzebuję odczytu” i kartę aplikacji.
- Koszt: `claude_code_debate_A`/`_B`/`_moderator`/`_summary` w Statystykach AI.
- Wyłączona integracja albo brak programu `claude` przy starcie debaty: moderator Claude Code jest pomijany (adnotacja w wyniku), a debata z uczestnikiem Claude Code nie startuje (komunikat w rozmowie).

## Komunikaty o błędach

| Komunikat | Co zrobić |
|---|---|
| „Nie znaleziono programu claude…” | Zainstaluj Claude Code albo podaj pełną ścieżkę w ustawieniach. |
| „Claude Code nie odpowiedział poprawnie…” po Sprawdź | Zaloguj się w terminalu: `claude /login`. |
| Przekroczony limit kosztu albo liczby kroków | Podnieś limit w Ustawienia → Claude Code i wyślij wiadomość ponownie. |
| Serwer zgód nie połączył się | Tura kończy się błędem i nic się nie wykonuje. Sprawdź, czy aplikacja działa i czy `claude` nie blokuje serwerów MCP w swoich ustawieniach. |
| Limit czasu | Podnieś limit czasu albo podziel zadanie na mniejsze. |

## Bezpieczeństwo

- Aplikacja nigdy nie uruchamia Claude Code z `--dangerously-skip-permissions` ani w trybie `bypassPermissions`.
- Proces dostaje okrojone środowisko: bez kluczy API i sekretów aplikacji.
- Zgody wracają przez prywatny kanał MCP przypisany do jednego zadania. Zewnętrzni klienci MCP tego narzędzia nie widzą i nie mogą go wywołać.
- Argumenty i wyniki narzędzi przed zapisem do bazy przechodzą maskowanie tokenów.
- Folder roboczy nie jest piaskownicą. Zatwierdzone polecenie działa z prawami Twojego konta.
