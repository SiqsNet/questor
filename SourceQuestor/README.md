# Quaestor

Klient Windows x64 w Tauri 2: czat przez dedykowane Claude Proxy, historia i prompty, praca lokalna PowerShell oraz logi techniczne w SQLite.

## Stały plik wydania

Każde uruchomienie `build.ps1` aktualizuje `../Wydanie/Quaestor.exe` i folder `../Wydanie/browser-runtime`. Nie twórz kolejnych katalogów `wydanie-v*` ani nie zwiększaj numerów wersji przy zmianach. Wymagane metadane wersji w package.json, Cargo i Tauri pozostają stałe. Przed zastąpieniem EXE zamknij aplikację uruchomioną z tego katalogu oraz odłącz korzystających z niej klientów MCP — adapter `--mcp` może nadal blokować plik bez widocznego okna. Po przejściu ze starej ścieżki ponownie skopiuj konfigurację MCP z ustawień.

## Aktualne funkcje

**Biblioteka i kontekst:** indeks pasujących skilli/referencji, wczytywanie na żądanie, konfigurowalne limity i panel budżetu. **Wyczyść czat** obok Pamięci projektu usuwa historię po potwierdzeniu, zachowując pamięć i statystyki. [Instrukcja](docs/biblioteka-kontekst.md).

**Koszt OpenAI:** edytowalny cennik JSON w Ustawieniach → Konfiguracja AI, automatyczne szacowanie nowych wywołań i ręczne uzupełnianie historii po podglądzie. Koszty szacowane mają oznaczenie ≈. [Instrukcja i format cennika](docs/koszty-openai.md), [przykładowy JSON](docs/openai-pricing.example.json).

**Plan etapów (B6):** opcjonalna sekwencja wykonanie → weryfikacja, bez wywoływania modelu pomiędzy krokami. Włącz ją w **Zadania AI → Plan etapów** dla wybranej rozmowy w trybie Praca lokalna. Każde polecenie podlega istniejącym zgodom; błąd, Stop lub restart zatrzymuje kolejne etapy. [Instrukcja planów](docs/plan-etapow.md).

Profil SSH może zapamiętać login i hasło. Wypełnienie obu pól wybiera logowanie hasłem; wybór profilu w terminalu używa go automatycznie. Sekret jest przechowywany przez Windows DPAPI i nie jest zwracany do formularza. Puste pole zachowuje zapisane hasło; osobna opcja usuwa je. Zmiana hosta, loginu, portu lub klucza hosta usuwa poprzedni sekret. Automatyczne logowanie korzysta ze standardowego uwierzytelniania password i jednej próby; przy MFA użyj ręcznej sesji. Poświadczenie przekazuje jednorazowy pomocnik OpenSSH ASKPASS, poza argumentami procesu i przewijanym wyjściem terminala.

„Wykonaj zawsze” dla SSH i odczytów (od 13.11.2026): karty „Sesja SSH” i „Diagnostyka lokalna” mają przycisk **Wykonaj zawsze**. Zgoda jest zapisywana dla całego czatu i obowiązuje do wyłączenia, także po restarcie aplikacji. Obejmuje terminal lokalny i SSH, diagnostykę, działania przeglądarki, konfigurację, zlecenia oraz narzędzia Claude Code i Codex. Nie ma pauzy po 25 krokach. Otwarcie terminala, błąd, nowa wiadomość i zmiana dostawcy nie cofają zgody. Globalne „Wykonuj zawsze” (Ustawienia → Praca lokalna) obejmuje działania w otwartym czacie. Pytania wymagające odpowiedzi pozostają ręczne. Przycisk Zatrzymaj przerywa pracę, a przycisk Wyłącz przy informacji o zgodzie wyłącza automat.

Błąd polecenia (od 13.11.2026): polecenie zakończone błędem (np. kod wyjścia różny od zera w SSH) nie przerywa już pracy. Agent dostaje wynik z komunikatem `[TOOL_ERROR]` i ma spróbować innej metody. Pracę zatrzymują dopiero 3 kolejne błędy w jednej turze (`[TOOL_FAILED]` z listą wykonanych kroków). Przekroczenie limitu czasu nadal zatrzymuje pracę.

Terminal lokalny (od 13.11.2026): w rozmowie z agentem lokalnym albo Claude Code jest jeden przycisk **Terminal**. W oknie, na liście „Sesja terminala”, grupa **Ten komputer** zawiera „Terminal lokalny · bash” i „Terminal lokalny · PowerShell 7” (na Windows: PowerShell 7 i Windows PowerShell), a grupa SSH „Wpis ręczny” i zapisane profile. Po wybraniu terminala lokalnego pola SSH znikają, a przycisk zmienia się na „Uruchom powłokę”. To jedna trwała powłoka na tym komputerze: startuje w folderze roboczym rozmowy, z Twoimi prawami i bez kluczy API aplikacji. Okno działa jak terminal SSH (maksymalizacja, pełny ekran, Ctrl+C kopiuje zaznaczenie, bez zaznaczenia przerywa polecenie; nadal Ctrl+Shift+C/V). Po kliknięciu **Udostępnij agentowi** model prowadzi w niej pracę tak samo jak w sesji SSH: każde polecenie na karcie „Terminal lokalny · …” (przycisk „Wykonaj w terminalu”), z „Wykonaj zawsze” dla całego czatu. W odróżnieniu od „Pracy lokalnej” katalog, zmienne i aktywne środowiska (np. venv) zostają między krokami, a wszystko widać na żywo. Claude Code korzysta z niej przez `terminal_run`. W rozmowie może działać jeden terminal naraz (SSH albo lokalny). W PowerShellu w tym terminalu wyłączony jest PSReadLine (zostaje podstawowa edycja linii), bo przy poleceniach wpisywanych przez agenta gubi wejście; wynik polecenia PowerShell pojawia się po jego zakończeniu.

Klucz hosta SSH (od 13.11.2026): pierwsze połączenie z nowym serwerem zapamiętuje jego klucz w `known_hosts` (`StrictHostKeyChecking=accept-new`) i nie wymaga już ręcznego wklejania klucza. Jeśli klucz serwera później się zmieni, połączenie zostanie zablokowane; po zamierzonej zmianie (np. reinstalacji serwera) usuń stary wpis poleceniem `ssh-keygen -R <host>`. Klucz wpisany w profilu nadal wymusza ścisłe sprawdzenie. W Logach aplikacji (kategoria `ssh`) widać start połączenia, zapamiętanie klucza, zalogowanie, rozłączenie i udostępnienie agentowi, a przy nieudanym połączeniu przyczynę i komunikat OpenSSH. Treść sesji i wpisywane znaki nie są logowane.

Edycja zapisanej sesji SSH otwiera osobny modal z pełnymi parametrami profilu, przyciskami zapisu i anulowania oraz obsługą Escape. Pola i opisy mają niezależne odstępy między wierszami. Zmiana profilu dotyczy kolejnych połączeń i nie rozłącza trwającej sesji.

Ustawienia są podzielone na Konfigurację AI, Sesje SSH, Pracę lokalną, Sesje MCP, Logi i dane oraz Wygląd. Menu znajduje się obok formularza, a na mniejszym ekranie nad nim. Przełączanie sekcji zachowuje szkice. Claude Proxy, praca lokalna i retencja logów mają oddzielny zapis; motyw zapisuje się od razu. Klikalne okruszki w nagłówku prowadzą do czatu oraz sekcji głównej ustawień.

Terminal SSH jest osobny dla każdej rozmowy. Otwarcie terminala w nowym czacie tworzy nową instancję; przełączanie rozmów i ukrycie okna nie przerywa połączenia. Po powrocie wybierz Terminal SSH, aby przywrócić tę samą sesję i jej ekran. Można utrzymywać do 16 połączeń jednocześnie. Udostępnienie agentowi obowiązuje wyłącznie w rozmowie właściciela. Po udanym udostępnieniu okno SSH ukrywa się, a fokus wraca do pola wiadomości tej rozmowy; sesja nadal działa. Przy błędzie udostępnienia okno pozostaje otwarte. Rozłączenie lub usunięcie jednej rozmowy nie zamyka terminali pozostałych; zamknięcie aplikacji kończy wszystkie sesje. Po restarcie trzeba połączyć się ponownie.

Przycisk Powiększ czat / Przywróć widok czatu jest zakotwiczony przy prawej krawędzi górnego paska, również w powiększonym widoku i przy wąskim oknie. Zadania AI znajdują się bezpośrednio obok aktywnych skilli i referencji. Eksport Markdown i JSON tworzy wspólną grupę po prawej stronie paska; przyciski paska mają jednakową wysokość i wspólną linię środkową. Przy małej szerokości górny pasek zwiększa wysokość i zawija przyciski do kolejnych wierszy; miejsce przycisku powiększania pozostaje zarezerwowane.

W **Ustawieniach → MCP** dostępny jest kreator udostępnienia aplikacji innym narzędziom i dodawania zewnętrznych serwerów. Modal pokazuje sprawdzony stan kanału MCP, ścieżkę programu, argumenty, wewnętrzny adres kanału Windows i listę narzędzi. Gotową konfigurację `mcpServers` można skopiować do klienta obsługującego STDIO. Aplikacja musi pozostać otwarta na tym samym koncie Windows. Nie udostępnia publicznego endpointu HTTP MCP.

Analiza projektu przez agenta lokalnego (od 12.11.2026, bez zmiany wersji). Narzędzie `diagnostics` ma dwie nowe operacje tylko do odczytu, obie wymagają zatwierdzenia:
- `scan_project` rozpoznaje strukturę repozytorium. Zwraca katalogi, pliki źródłowe, pliki konfiguracji i statystykę rozszerzeń. Pomija `target`, `node_modules`, `dist`, `build`, `.git`, katalogi wydań (`Wydanie`, `wydanie-v*`), runtime'y (`.tools`, `browser-runtime`, `.venv`) i cache, ale wymienia je z nazwy i regułą. Pliki binarne tylko zlicza. Pliki wrażliwe (`.env`, klucze, poświadczenia) tylko wymienia, bez odczytu treści.
- `read_files` czyta treść wskazanych plików z numerami linii. Limity: do 8 plików, do 400 linii na plik, 12 000 B na plik i 16 000 B łącznie. Odczyt nie wychodzi poza `root` i nie podąża za dowiązaniami. Plików binarnych i wrażliwych nie czyta. Obcięcie zgłasza polami `truncated` i `next_start_line`.

Skan ograniczony zamierzonym zakresem (limit głębokości, pominięte dowiązania, wykluczenia) kończy się statusem Powodzenie z opisem pominięć, a wynik trafia do modelu. Wynik częściowy (limit czasu lub wpisów, błędy odczytu, obcięcie) też trafia do modelu, z komunikatem `[TOOL_PARTIAL]`. Timeout polecenia, błąd i anulowanie nadal zatrzymują pracę. Identyczne działanie nie jest wykonywane drugi raz: model dostaje poprzedni wynik, a jeśli dalej je powtarza, praca kończy się komunikatem `[NO_PROGRESS]` z listą wykonanych kroków. W długiej turze starsze wyniki narzędzi są skracane w kontekście modelu, ale pełne dane zostają w kartach.

## Claude Code (od 12.11.2026)

Aplikacja uruchamia Claude Code zainstalowany na tym samym komputerze (Windows albo Linux). Claude Code może być dostawcą rozmowy, który pracuje na plikach w folderze roboczym, albo wykonawcą zleceń od Claude Proxy, OpenAI czy OpenRouter. Każde działanie zmieniające pliki albo uruchamiające polecenia zatwierdzasz na karcie w rozmowie; „Wykonaj zawsze” zapamiętuje zgodę dla całego czatu do jej wyłączenia. Włączysz to w **Ustawieniach → Claude Code** (potem **Sprawdź**). Claude Code korzysta z własnego logowania (`claude /login`), a aplikacja nie przekazuje mu kluczy API.

Od 13.11.2026 Claude Code może też pracować w udostępnionej sesji SSH (narzędzie `ssh_run`, każde polecenie na karcie zgody), a przy zleceniach widać podgląd jego pracy na żywo.

AI Proxy (dawniej „Claude Proxy”, od 13.11.2026): aplikacja nie ma już wpisanego adresu domyślnego. Adres i token podajesz w Ustawienia → Konfiguracja AI. Adres jest opcjonalny: pole można zostawić puste albo wyczyścić i zapisać, jeśli nie korzystasz z AI Proxy. Wskaźnik w górnym pasku pokazuje wtedy „AI Proxy nieskonfigurowany” (bez prób połączenia), przyciski testów proxy są nieaktywne, a rozmowy korzystają z OpenAI, OpenRouter albo Claude Code.

Pełny opis: [docs/claude-code.md](docs/claude-code.md).

## Debata dostawców AI (od 13.11.2026)

Po zakończeniu pracy w terminalu dwóch uczestników (domyślnie OpenAI i OpenRouter; każdy może być też Claude Code) ocenia efekt na faktycznych wynikach poleceń i dyskutuje do wspólnej wersji oceny i listy poprawek. Wykonawcą jest agent lokalny (AI Proxy, OpenAI, OpenRouter w trybie Agent lokalny) albo Claude Code. Włączysz to przełącznikiem **Debata po zakończeniu pracy** nad polem wiadomości; tam też wybierasz uczestników, modele, opcjonalnego moderatora (Claude Code, OpenAI, OpenRouter) i liczbę rund (1–4). Przycisk **Poddaj debacie** uruchamia debatę ręcznie.

- Runda 0: uczestnicy oceniają niezależnie. Kolejne rundy: każdy widzi stanowisko drugiego. Zgoda = obaj akceptują tę samą wersję (np. `B1`).
- Uczestnik może poprosić o odczyt stanu (najwyżej 2 polecenia na rundę) w udostępnionym terminalu. Każdy odczyt zatwierdzasz na karcie „Debata · odczyt (…)”; „Wykonaj zawsze” działa jak przy innych kartach.
- Moderator może zakończyć debatę albo odrzucić pozorną zgodę. Niedostępny moderator Claude Code → debata bez moderatora (z adnotacją).
- Stan debaty widać zawsze w pasku nad polem wiadomości (runda, na kogo czekamy i jak długo, koszt, Zatrzymaj), a szczegóły w panelu **Debata · runda X/N** pod rozmową (decyzje, wersje, treść). Gdy obaj uczestnicy dwa razy z rzędu podtrzymują własne wersje, debata kończy się impasem zamiast czekać do limitu rund. Wynik trafia do rozmowy jako „Debata · wynik”, a przycisk **Zleć poprawki** wysyła listę poprawek wykonawcy. O poprawkach zawsze decydujesz Ty.
- W trakcie debaty nowa wiadomość w tej rozmowie jest blokowana. Koszt debaty widać w panelu i w Statystykach AI (`<dostawca>_debate_A`, `_B`, `_moderator`, `_summary`). Limitu USD nie ma.

## Nowości 0.5.0

W czacie dostępny jest przycisk **Zadania AI**. Otwiera ciemne półprzezroczyste okno nad czatem, bez gradientów i połysku, domyślnie przy prawym górnym rogu. Okno można przeciągać za nagłówek i zamknąć krzyżykiem lub klawiszem Escape; nie przesuwa treści czatu. Pozycja jest utrzymywana w granicach okna aplikacji. Pozycja menu z kalendarzem nosi nazwę **Harmonogram**. Panel pozostaje dostępny podczas pracy agenta: pokazuje bieżące zadania, wyniki analiz w tle, podzadania oraz wspólną oś zdarzeń. Można uruchomić analizę w tle, utworzyć podzadanie wybranego zadania, przekazać zmianę kierunku lub zatrzymać zadanie razem z jego dziećmi.

- **Rejestr narzędzi i wywołania natywne:** dozwolone narzędzia wynikają ze schematu bieżącej tury. OpenAI Responses używa `function_call`, OpenRouter — `tool_calls`. Niekompletne, nieznane i wielokrotne wywołania są odrzucane. Natywne wywołanie tworzy propozycję; PowerShell, SSH, przeglądarka i diagnostyka nadal przechodzą przez zatwierdzanie. Zgodny starszy JSON pozostaje obsługiwany, a Claude Proxy zachowuje swój kontrakt JSON. Wybrany model bezpośredniego dostawcy musi obsługiwać funkcje.
- **Budżet kontekstu:** domyślnie 262 144 szacowanych tokenów (od 13.11.2026; wcześniej 32 768), w tym 4096 rezerwy odpowiedzi i 2048 systemowej. Budżet można zmienić dla rozmowy w panelu. Szacunek uwzględnia instrukcje, historię i definicje narzędzi; nie jest tokenizerem konkretnego modelu. Starsze zakończone tury są zastępowane trwałymi wyciągami z identyfikatorami źródeł. To kompresja ekstraktywna, bez płatnego wywołania modelu. Pełna historia pozostaje w SQLite. Bieżąca wiadomość i oczekujące argumenty narzędzi nie są po cichu obcinane.
- **Steering:** korekta jest przypisana do konkretnego zadania i rozmowy. W trakcie oczekiwania na model może rozpocząć nową próbę z poprawionym kontekstem; w trakcie narzędzia czeka na granicę kroku. Nie cofa wykonanych działań. Oczekujące propozycje są unieważniane, a automatyczne zatwierdzanie w interfejsie zatrzymywane. Wznowienie nie odtwarza anulowanego zadania. Zapis korekty i jej odbiór są jedną transakcją SQLite.
- **Zdarzenia:** wspólna, trwała oś obejmuje przygotowanie kontekstu, żądania do modelu, walidację, propozycje i wyniki narzędzi, steering i zakończenie zadania. Metadane nie zawierają pełnych promptów, skryptów ani stdout. Historia zdarzeń ma limit 100 000 rekordów.
- **Analizy w tle:** dwa równoległe wykonania, kolejka do 12 aktywnych analiz, do 4 dzieci na zadanie i głębokość do 2. Każde podzadanie ma izolowaną, zarchiwizowaną rozmowę roboczą i dziedziczy budżet kontekstu. Wynik wraca do panelu i rozmowy źródłowej. Podagenci analizują przekazany materiał — nie wykonują lokalnych narzędzi. Agent może zaproponować utworzenie podzadania przez zatwierdzaną operację `diagnostics / spawn_analysis`.

Zadania w tle działają tylko przy otwartej aplikacji. Po restarcie niedokończone zadania są oznaczane jako przerwane i nie uruchamiają się ponownie. Dodatkowe próby po steeringu i analizy w tle korzystają z API dostawcy; przerwanie oczekiwania nie gwarantuje anulowania obliczeń po jego stronie.

Mechanizmy inspirowane architekturą [PicoClaw](https://github.com/sipeed/picoclaw): rejestrem narzędzi, ContextManager, steeringiem, Runtime Events i SubTurn. Implementacja zachowuje Rust/Tauri i SQLite tej aplikacji.

Weryfikacja: 84 testy Rust, TypeScript/Vite oraz test interfejsu w przeglądarce z atrapą backendu. Testy obejmują natywne wywołania obu API, zachowanie zatwierdzania, budżety i trwałość kompresji, izolację steeringu, anulowane wznowienie, transakcyjny rollback korekty, asynchroniczne wyniki, limity i kaskadowe anulowanie. Testy nie używają rzeczywistych kluczy AI ani produkcyjnej bazy użytkownika.

## Poprawki 0.4.19

Walidacja odpowiedzi odbywa się przed oznaczeniem żądania jako sukcesu w logach i pomiarach API. Obejmuje JSON dostawcy, niepusty tekst, ukończenie odpowiedzi oraz kontrakt i dozwolone rodzaje działań agenta. Metadane zużycia są zachowywane także dla odpowiedzi odrzuconej przez walidację. Teksty odpowiedzi i klucze nie są dołączane do diagnostyki żądania.

Włączony w ustawieniach fallback działa również po błędzie dostawcy wybranego bezpośrednio. Pomija źródłowego dostawcę, sprawdza konfigurację pozostałych i nie tworzy pętli. Błędy sieciowe, timeouty, 429, 5xx i błędy kontraktu mogą uruchomić kolejną próbę. Anulowanie, odmowa modelu, 400/401/403 i lokalne błędy nie uruchamiają fallbacku. Polecenia PowerShell nie są ponawiane, a propozycje zapasowego modelu nadal wymagają zatwierdzenia.

Limit pojedynczej odpowiedzi wynosi 90 s; cała tura AI wraz z fallbackiem ma limit 180 s. Po przerwaniu zamykane są pomiary API i zwalniany stan aktywnej tury. Przerwane żądanie może mieć status `unknown`, ponieważ dostawca mógł już je przetworzyć. Kolejne próby nie gwarantują anulowania ani braku kosztu poprzedniej próby.

Każde żądanie ma `request_id` i wspólny dla tury `task_id`. Log zawiera dostawcę, żądany i raportowany model, czas, status HTTP, identyfikator upstream (jeżeli dostępny), typ błędu, wynik walidacji i znacznik fallbacku. Zdarzenia fallbacku można połączyć z żądaniami przez `task_id`. PowerShell odróżnia błąd składni, brak narzędzia i brak dostępu; poprawiony skrypt wymaga nowego zatwierdzenia.

Walidacja wydania: 66 testów Rust oraz kompilacja TypeScript/Vite. Regresje obejmują HTTP 200 z wadliwym kontraktem, wyczerpanie fallbacku, pomijanie źródłowego dostawcy, timeouty, urwany transport, anulowanie i przerwanie zadania oraz zachowanie zatwierdzania narzędzi. Testy używają lokalnych serwerów HTTP i tymczasowych baz, bez żądań do rzeczywistych kont AI.

## Poprawki 0.4.18

- Agent lokalny ma zatwierdzane narzędzie `diagnostics`: `read_app_logs` czyta wyłącznie logi techniczne przez wbudowane SQLite, a `scan_directory` wykonuje ograniczony odczyt folderu. Nie wymaga to `sqlite3.exe` ani `System.Data.SQLite`.
- Logi są odczytywane osobnym połączeniem tylko do odczytu, ze stronami do 100 rekordów i limitem wyniku 24 KB. Filtry obejmują okno do 5000 identyfikatorów; `next_before_id` wskazuje kolejną stronę lub starsze okno. Długie pola są skracane. Zajętość bazy jest zgłaszana po najwyżej sekundzie oczekiwania na blokadę.
- Skan ma budżet 10 sekund, limit 10 000 wpisów i głębokość od 0 do 3. Pomija dowiązania oraz punkty ponownej analizy, zlicza błędy dostępu i pokazuje do 20 największych odczytanych plików. Rozmiary są logicznymi rozmiarami odczytanych plików, nie pomiarem fizycznego zajęcia dysku. Limit czasu jest sprawdzany pomiędzy operacjami systemu plików; pojedyncza zablokowana operacja I/O może go wydłużyć.
- Wynik częściowy ma osobne oznaczenie i nie jest przedstawiany jako pełny rozmiar katalogu. Timeout, wynik częściowy i błąd narzędzia zatrzymują dalsze kroki. Wyniki pozostają w karcie; kontynuacja wymaga nowej wiadomości użytkownika.
- Żądania agenta lokalnego do OpenAI wymagają schematu JSON przez `text.format` z `strict: true`, zgodnie z [oficjalną dokumentacją Structured Outputs](https://developers.openai.com/api/docs/guides/structured-outputs). Model musi obsługiwać ten format. Błędy formatu, przerwane generowanie, odmowa modelu, timeout sieciowy i brak narzędzia mają oddzielne komunikaty. Nie ponawiamy automatycznie żądań ani poleceń.
- Naprawiono budowanie po przeniesieniu projektu: lokalny magazyn pnpm, bez ścieżki do poprzedniego konta Windows; nazwa katalogu wydania pochodzi z `package.json`.

Walidacja: 57 testów Rust oraz kompilacja TypeScript/Vite. Testy API używają lokalnych serwerów testowych; nie potwierdzają zachowania konkretnego modelu na prawdziwym koncie. Testy diagnostyki używają tymczasowych danych i nie modyfikują bazy użytkownika.

## Poprawki 0.2.1

Folder roboczy jest zawsze widoczny w czacie: można wpisać ścieżkę lub wybrać ją przyciskiem „Wybierz folder”. Zapisany folder staje się domyślnym dla nowych rozmów. Zmiana aktualizuje też folder poleceń tej rozmowy oczekujących na zatwierdzenie; karta pokazuje nową ścieżkę. Folderów wykonywanych i historycznych poleceń nie zmieniamy. Ścieżka musi istnieć i wskazywać katalog; aplikacja nie wykona polecenia przed zakończeniem zapisu folderu.

Przycisk „Usuń” ma stonowane tło, subtelny czerwony tekst i obramowanie w jasnym oraz ciemnym motywie.
## Nowości 0.2.0

- **Tokeny:** sumy wejścia/wyjścia/cache i total oraz koszt raportowany przez proxy, dla rozmowy i całej aplikacji. Pomiar od wersji 0.2; starszych rozmów nie przeliczamy wstecz. Brak pola API oznacza brak danych, nie rzeczywiste zero. Total pochodzi z API, cache nie jest dodawany drugi raz. To zużycie API, nie niezależny rachunek dostawcy.
- **Skille i referencje:** import plików albo folderów tekstowych MD/TXT/JSON/YAML, zapis snapshotów w SQLite, podgląd, włączanie i wyłączanie. Nowy materiał jest domyślnie nieaktywny. Aktywne materiały są używane globalnie, także po restarcie; aplikacja dobiera fragmenty według słów i priorytetu metodyki. Podgląd kontekstu pokazuje dobrane fragmenty. Zmiana pliku źródłowego wymaga ponownego importu. Nie ma trenowania modelu ani embeddings; pełna biblioteka nie jest wysyłana przy każdym pytaniu. Limity: 200 plików, 512 KB na plik, 5 MB na import; kontekst materiałów do 24 tys. znaków. Katalogi prywatne, .env, symlinki i pliki binarne są pomijane.
- **Zadania:** miesięczny kalendarz, data/godzina, prompt i harmonogram jednorazowy/codzienny/cotygodniowy w Europe/Warsaw, z zachowaniem godziny lokalnej przy zmianie czasu. Termin zmienia status na „Do wykonania”; przycisk Uruchom wysyła prompt do nowej rozmowy. Jest to harmonogram ręcznie uruchamianych zadań, bez pracy po zamknięciu programu. Pominięte terminy nie powodują lawiny wywołań. Zadanie uruchamia zwykły czat; PowerShell wymaga trybu lokalnego w rozmowie i osobnej zgody. Powodzenie joba oznacza uzyskanie odpowiedzi modelu, nie wykonanie wszystkich zaproponowanych działań.
- **Konfiguracja przez prompt:** zawsze dostępna referencja „Polecenia aplikacji Quaestor”. Model może proponować zmianę motywu/adresu/interpretera/limitów, zapis/usunięcie promptu, włączenie materiału i utworzenie/zmianę/usunięcie zadania. Każda operacja pojawia się jako karta z konkretnym JSON-em i wymaga zatwierdzenia. Bez wykonywania SQL czy PowerShell do zmiany ustawień. Token wpisuje się tylko w chronionym polu ustawień, a import wymaga wyboru plików. Wyłączone materiały nie są kontekstem. Nazwy zadań i zapisanych promptów mogą być dołączone przy konfiguracji przez czat.

Przykłady: „Zmień motyw aplikacji na jasny”; „Utwórz zadanie na jutro o 09:00: przygotuj plan przeglądu backupu”; „Zapisz prompt o nazwie Diagnostyka DNS z treścią …”. Przy niejednoznacznej godzinie model powinien dopytać. Sprawdź treść karty i termin przed zatwierdzeniem.

Nowa wersja korzysta z dotychczasowej bazy i zaszyfrowanego tokenu, dodając tabele. Zamknij wcześniejszą wersję przed uruchomieniem nowej; dozwolona jest jedna instancja.

## Uruchomienie

Gotowy plik: `../Wydanie/Quaestor.exe`. Zachowaj obok niego folder `browser-runtime` z tego samego wydania. Wymagany Microsoft Edge WebView2 Runtime (na tym komputerze jest zainstalowany). Wydanie przenośne nie wymaga uruchamiania jako administrator ani serwera deweloperskiego. Interfejs jest wbudowany w EXE. Połączenie z Claude wymaga sieci i działającego proxy.

Przy starcie lampka sprawdza GET /health. Zielony kolor oznacza HTTP 200 i status ok proxy; osobny test tokenu i odpowiedzi Claude jest w ustawieniach.

W ustawieniach podaj token projektu. Jest szyfrowany przez Windows DPAPI dla bieżącego konta i zapisywany w bazie; GUI nie odczytuje go ponownie w postaci jawnej. Zmiana adresu proxy bez nowego tokenu usuwa przypisanie poprzedniego tokenu. Token nie jest wbudowany w EXE ani źródła.

## Czat i praca lokalna

Lewy panel zawiera historię rozmów i zapisane prompty. Prompty można tworzyć, edytować i wstawiać do czatu. Rozmowy można przypinać, zmieniać ich tytuły, archiwizować i usuwać. Eksport rozmowy jest osobną czynnością użytkownika.

Tryb Czat wysyła historię do /ask. Tryb Praca lokalna używa /ask/json do otrzymania propozycji PowerShell. Podaj istniejący folder roboczy; każda propozycja pokazuje pełny skrypt i wymaga kliknięcia Wykonaj. Odrzucenie nie uruchamia procesu. Wynik jest zapisywany i przekazywany modelowi do analizy. Liczba kroków w turze nie jest ograniczona; każdy krok wymaga zatwierdzenia, a pracę przerywa przycisk Zatrzymaj. Standardowo używany jest PowerShell 7, jeśli jest zainstalowany, inaczej Windows PowerShell 5.1.

Folder jest miejscem pracy, nie izolacją: zatwierdzony PowerShell działa z prawami konta Windows. Przycisk Zatrzymaj kończy lokalny proces i jego potomków objętych Job Object. Nie cofa już wykonanych zmian. Przerwanie oczekiwania na HTTP może nie przerwać obliczeń serwera. Nie ma automatycznych ponowień żądań ani automatycznego wznowienia działań po restarcie.

## Dane i logi

Wspólna baza: `%LOCALAPPDATA%\Quaestor\Quaestor.sqlite3`. Zawiera rozmowy, wiadomości, prompty, wyniki PowerShell, ustawienia, zaszyfrowany token oraz tabelę technical_logs. Nie powstają osobne pliki logów JSON. SQLite może tworzyć własny plik dziennika transakcji.

Widok Logi aplikacji pokazuje zdarzenia także po ponownym uruchomieniu. Dostępne są filtry, wyszukiwanie, paginacja i szczegóły JSON rekordu. Log techniczny zapisuje statusy i korelacje, bez pełnych promptów i stdout; treści są w historii rozmowy. Tokeny projektu są maskowane przed utrwaleniem treści. Nie oznacza to wykrywania dowolnego sekretu w danych użytkownika.

Retencja logów: domyślnie 30 dni, maksymalnie 100 000 rekordów; czyszczenie przy starcie i zapisie ustawień. Brak możliwości zapisu powoduje widoczny błąd i blokuje start polecenia wymagający zapisu zatwierdzenia. Baza nie jest automatycznie zastępowana pustą.

Motyw Jasny/Ciemny/Systemowy wybiera się w ustawieniach. Wybór jest zachowany w SQLite; wariant Systemowy reaguje na ustawienia Windows.

## Budowa ze źródeł

### Diagnostyka SQLite

Lokalne narzędzie CLI: `.tools/sqlite/sqlite3.exe` (SQLite 3.54.1, Windows x64), pobrane z https://www.sqlite.org/download.html i zweryfikowane sumą SHA3-256 archiwum: `e171f3993a992edf076746926dd52b5e2ebfabaee38818e74987e1d8112ab987`. Do analizy działającej aplikacji używaj trybu tylko do odczytu i ograniczaj liczbę rekordów:

```powershell
& .\.tools\sqlite\sqlite3.exe -readonly -json -cmd '.timeout 1000' "$env:LOCALAPPDATA\Quaestor\Quaestor.sqlite3" 'SELECT id,timestamp_utc,category,action,status FROM technical_logs ORDER BY id DESC LIMIT 100;'
```

### Kompilacja

React + TypeScript + Vite, Rust/Tauri 2, reqwest, rusqlite. `pnpm-lock.yaml` i `src-tauri/Cargo.lock` utrwalają wersje zależności. Budowanie:

- **Windows:** `./build.ps1` (wynik: `../Wydanie/Quaestor.exe`). Wymaga Node 24 z pnpm. `build-env.ps1` używa przenośnego toolchainu z `.tools` (`msvc`, `rustup`, `cargo`), jeśli jest. Bez niego bierze systemowy rustup (https://rustup.rs) i Visual Studio Build Tools z obciążeniem „Desktop development with C++”. Przenośne MSVC przygotujesz w `.tools` poleceniem `python portable-msvc.py --accept-license` uruchomionym w tym katalogu. Rejestr crate'ów i magazyn pnpm odtwarzają się same przy pierwszym buildzie.
- **Linux (Ubuntu/Debian):** `./build-linux.sh` (wynik: `Wydanie/*.deb`), opis w `README-LINUX.md`.

Katalogi `node_modules`, `dist`, `src-tauri/target` i `.linux-build` powstają przy budowaniu i można je bezpiecznie usunąć. Toolchain nie jest potrzebny do uruchomienia EXE.

Testy Rust: `cargo test --locked --manifest-path src-tauri/Cargo.toml` po wczytaniu `build-env.ps1`. Obejmują DPAPI, ograniczenia procesu, Unicode, timeout/anulowanie, potomków, duży stdout/stderr, odrzucenie zgody, trwałość historii, kontekst i powiązanie tokenu z adresem.

CLI serwisowe: `--configure-token-stdin` odczytuje token z jednego wiersza stdin i zapisuje go przez DPAPI; nie podawać tokenu jako argumentu. `--self-test` oraz `--self-test-v2` odczytują token ze stdin (pusty stdin używa istniejącego zaszyfrowanego tokenu) i wykonuje ograniczony test API oraz dokładnie zatwierdzonego testowego Write-Output w tymczasowej bazie. Nie przekazuj tokenu w argumentach ani włączonym transkrypcie powłoki.

## Pozostałe ograniczenia

Odpowiedzi pojawiają się po odebraniu całej odpowiedzi API; streaming SSE nie jest włączony. Folder pracy można edytować w polu tekstowym albo wybrać w oknie systemowym. Historia lokalna jest źródłem kontekstu; brak zależności od trwałości sesji proxy. Długie treści są jawnie ograniczane w kontekście, a oryginały pozostają w bazie. Wydanie nie posiada podpisu Authenticode.


## Agenty lokalne Claude Code i Codex

Wspólne ustawienia, karty zgód, podgląd i rotacja wykonawcy: [instrukcja agentów lokalnych](docs/local-agents.md).

## Wtyczki: motywy i języki (od 16.11.2026)

Quaestor przyjmuje wtyczki w postaci jednego pliku `.json`: motyw kolorów (`type: theme`) albo język interfejsu (`type: language`). Instalacja: **Ustawienia → Wtyczki** → „Zainstaluj wtyczkę…” albo przeciągnięcie pliku. Wybór: **Ustawienia → Wygląd** albo widget w stopce paska bocznego (kod języka i ikona trybu). Gotowe wtyczki i opis formatu: `docs/wtyczki/` (`theme-quaestor`, `lang-en`, `README.md`).

### Obsługa czatu i terminala (Windows, 17.11.2026)

- „Wykonaj zawsze” zapisuje zgodę w bazie dla konkretnego czatu, do kliknięcia „Wyłącz”; obejmuje kolejne tury i restart. Nie znika po otwarciu terminala, błędzie lub zmianie dostawcy; nie ma pauzy po 25 krokach. Pytania wymagające wpisania odpowiedzi pozostają ręczne.
- Ikona ⓘ przy komunikatach o zmianie dostawcy oraz błędach/przerwaniu tury pokazuje zachowane zdarzenia tej tury: komunikat błędu, modele, HTTP, czas i szczegóły techniczne. Gdy logi zostały usunięte, informuje o ich braku.
- „Udostępnij agentowi” zachowuje terminal w docku; chowa tylko pływające okno. Można udostępnić terminal podczas trwającej odpowiedzi: aktywne zadanie otrzymuje korektę i może użyć sesji w kolejnym kroku.
- „Zduplikuj sesję SSH” otwiera osobne połączenie w pływającym oknie do pracy ręcznej, również gdy terminal agenta jest w docku. Połączenia mają niezależną powłokę i wynik; duplikat nie jest udostępniany modelowi.
- Bez udostępnionej sesji SSH agent ma proponować polecenie w bloku kodu z kopiowaniem i sugerować „Udostępnij agentowi”. Aplikacja nie uruchamia wtedy rozpoznanych poleceń klienta SSH z kart narzędzi.

## Cel zadania i ochrona terminala

Cel zadania jest zapisywany osobno od streszczeń. Pytanie o status i zmiana terminala nie zastępują pierwotnego zlecenia. Dopiski i ograniczenia użytkownika zachowują pierwszeństwo przed roboczymi wnioskami modelu.

Podczas pracy agenta kliknięcie terminala, wpisanie znaku lub „Przejmij klawiaturę” wymaga potwierdzenia. „Pozostaw agentowi” i Escape zachowują udostępnienie. Przejęcie może przerwać dalszą pracę agenta, ale nie zamyka SSH; przypadkowy pierwszy klawisz nie jest wysyłany. Zaznaczanie i kopiowanie Ctrl+C pozostają dostępne.

W ustawieniach trybu autonomicznego można zmienić liczbę powtarzalnych wyników bez nowych danych (domyślnie 6; 0 wyłącza kontrolę) i limit jednego ponowienia uciętej odpowiedzi (domyślnie 8192 tokenów; 0 wyłącza ponowienie). Ucięta odpowiedź jest ponawiana u tego samego dostawcy, bez wykonania częściowego polecenia. Kolejne wyczerpanie limitu zatrzymuje krok zamiast przełączać dostawcę.

Bieżące wyniki pracy mają pierwszeństwo przed starszą rozmową: mały skrypt lub wynik polecenia trafia do modelu w całości, gdy mieści się w dostępnym kontekście. Najpierw ograniczana jest starsza historia. Wyniki przekraczające dostępny kontekst lub limit bezpiecznego odczytu są jawnie oznaczane jako częściowe i można doczytać je przez read_result; pełny zapis w karcie pozostaje bez zmian.

Limit kontekstu i limit odpowiedzi to różne ustawienia. W Ustawienia → Tryb autonomiczny pole „Limit pierwszej odpowiedzi” określa max_output_tokens wysyłane do OpenAI (albo max_tokens do OpenRouter). Limit ponowienia ma zastosowanie dopiero po ucięciu odpowiedzi. Czat z własną rezerwą w panelu Zadania AI zachowuje własne ustawienie. Dla GPT-6 w agencie lokalnym można też wybrać poziom rozumowania; niski poziom ogranicza czas planowania.

## Aktualizacje WWW (Windows portable)

Przycisk Aktualizacje aplikacji w prawym górnym rogu sprawdza kanał https://pomoclider.pl/questor/. Pobieranie podpisanych różnic działa w tle, a restart wymaga potwierdzenia i zakończenia aktywnej pracy. [Instrukcja użytkownika i wydawcy](docs/aktualizacje.md). Ctrl+kółko myszy reguluje rozmiar całego interfejsu, tak jak Ctrl+plus/minus.
