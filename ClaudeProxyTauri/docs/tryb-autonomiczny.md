# Tryb autonomiczny

Tryb autonomiczny pozwala agentowi wykonać zadanie w pętli, bez klikania zgody przy każdym kroku. Agent pracuje, dopóki nie da odpowiedzi końcowej, nie wyczerpie budżetu, nie trafi na akcję wymagającą Twojej zgody albo nie klikniesz **Zatrzymaj**. Działa w pracy lokalnej, z dostawcami OpenAI, OpenRouter i AI Proxy.

## Włączanie

- W rozmowie: przełącznik **Tryb autonomiczny** pod polem wiadomości (widoczny w pracy lokalnej).
- Domyślnie dla wszystkich rozmów: Ustawienia → Tryb autonomiczny → „Włączaj tryb autonomiczny domyślnie”.
- Podczas pracy nad polem wiadomości widać pasek: krok, upłynięty czas i koszt zadania.

## Budżet zadania

Praca zatrzymuje się po wyczerpaniu któregokolwiek limitu (domyślnie: 40 kroków, 30 minut, 2 USD; 0 USD oznacza brak limitu kosztu). Agent kończy komunikatem `[BUDGET_EXHAUSTED]` z listą wykonanych kroków. Napisz „kontynuuj”, aby otworzyć nowy budżet.

## Zgody

W Ustawieniach wybierasz, co agent może wykonać sam: diagnostykę (odczyt logów, skan folderu, odczyt plików), polecenia powłoki, polecenia w sesji terminala (SSH) i kliknięcia w przeglądarce. Zawsze czekają na Ciebie: zlecenia dla innych agentów, zmiany konfiguracji i zgody Claude Code.

Polecenia destrukcyjne (rekurencyjne usuwanie, `git push --force`, `git reset --hard`, `DROP TABLE`, formatowanie dysku, wyłączenie komputera i podobne) też czekają na Twoją zgodę, dopóki jest włączona opcja „Pytaj o zgodę przy poleceniach destrukcyjnych”. To heurystyka, a nie piaskownica: wyłączając tryb autonomiczny dla rozmowy lub ograniczając zgody, kontrolujesz ryzyko.

W rozmowie autonomicznej „Wykonaj zawsze” z paska rozmowy nie zatwierdza kart; zgody wydaje polityka z Ustawień.

## Błędy i czas

- **Kolejne błędy narzędzi przed zatrzymaniem** (domyślnie 3): błąd wraca do modelu, który próbuje innej metody; po przekroczeniu limitu praca się zatrzymuje (`[TOOL_FAILED]`). Obowiązuje także poza trybem autonomicznym.
- **Ostrzeżenia o powtórzeniu akcji** (domyślnie 1): ile razy model dostaje poprzedni wynik zamiast powtarzać identyczne działanie, zanim praca się zatrzyma (`[NO_PROGRESS]`).
- **Limit czasu jednego wywołania modelu** (domyślnie 180 s).
- **Poprawki odpowiedzi modelu** (domyślnie 2): gdy odpowiedź modelu łamie kontrakt narzędzi (np. argument poza limitem), agent dostaje komunikat z powodem i może ją poprawić, zanim zadanie zostanie przerwane. 0 wyłącza poprawki.

## Kompresja kontekstu

Gdy kontekst zadania przekroczy zadany procent budżetu (domyślnie 70%), starsze kroki bieżącego zadania są streszczane przez model, a ostatnie kroki (domyślnie 3) zostają w całości. Pełne wyniki zostają w kartach i w historii. Możesz wskazać tańszy model do streszczeń. Jeśli streszczanie się nie uda, zadanie toczy się dalej.

## Autonauka

Po zadaniu z co najmniej 3 krokami agent proponuje do 3 wniosków na przyszłość:

- **Proponuj:** w rozmowie pojawia się informacja „Agent proponuje wnioski z zadania”; przeglądasz, edytujesz i zapisujesz je albo odrzucasz.
- **Zapisuj automatycznie:** wnioski trafiają od razu do biblioteki jako niepotwierdzone.
- **Wyłączone:** agent niczego nie zapisuje.

Wnioski są referencjami `zadanie://…` w zakresie folderu rozmowy. Potwierdzasz je w bibliotece; do kontekstu zadań w tym folderze trafiają z oznaczeniem statusu.

## Wznawianie po restarcie

Jeśli aplikacja zamknęła się w trakcie pracy agenta, po uruchomieniu zadanie jest wznawiane (z notatką o przerwanych krokach), o ile rozmowa jest autonomiczna, a zadanie nie jest starsze niż zadany limit (domyślnie 120 minut). Zadania czekające na Twoją zgodę nie są wznawiane.

## Format historii kroków (opcja)

Domyślnie historia dotychczasowych kroków trafia do modelu jako tekstowy transkrypt. Opcja „Historia kroków jako wywołania funkcji i wyniki narzędzi” (OpenAI i OpenRouter, praca lokalna) wysyła ją w formacie, który dostawcy mają dla agentów: wywołania funkcji i powiązane z nimi wyniki. Modele są pod ten format trenowane. Kroki bez zapisanego identyfikatora wywołania (np. z AI Proxy albo sprzed włączenia opcji) zostają tekstem. Gdyby lista wiadomości naruszała reguły API dostawcy, aplikacja sama wraca do transkryptu i zapisuje ostrzeżenie w logach.

Porównanie obu formatów: po każdym zadaniu autonomicznym w logach (kategoria `autonomy`, akcja `task_summary`) jest wpis z formatem, liczbą kroków, tokenami wejścia, wyjścia i z cache, kosztem, błędami narzędzi i powtórzeniami. Uruchom to samo zadanie z opcją wyłączoną i włączoną i porównaj wpisy.

Wyniki porównania na żywo (6 przebiegów na format, proste zadanie): na OpenRouterze (z-ai/glm-5.3-flash) format natywny był szybszy o ok. 33% i tańszy o ok. 15% przy tej samej jakości; na OpenAI (gpt-5.4-mini) dawał wyższy udział cache i brak powtórzeń akcji, ale więcej kroków i więcej tokenów. Opcja zostaje domyślnie wyłączona; to wskazanie na małej próbie.

## Zadania cykliczne i uruchamianie automatyczne (cron)

W widoku **Harmonogram** zadanie może mieć cykl **Cron (wyrażenie)**: pięć pól `minuta godzina dzień miesiąc dzień-tygodnia` w czasie Europe/Warsaw, np. `30 8 * * 1-5` (dni robocze o 8:30), `*/15 * * * *` (co 15 minut), `0 9 1 * *` (pierwszego dnia miesiąca o 9:00). Obsługiwane są `*`, listy (`1,15`), zakresy (`1-5`), kroki (`*/5`, `10-40/15`), nazwy (`mon`, `jan`) i skróty `@hourly`, `@daily`, `@weekly`, `@monthly`, `@yearly`. Gdy ograniczysz jednocześnie dzień miesiąca i dzień tygodnia, wystarczy jeden z nich (jak w klasycznym cronie). Edytor pokazuje trzy najbliższe terminy albo powód odrzucenia wyrażenia.

Przełącznik **Uruchamiaj automatycznie** sprawia, że Quaestor sam uruchomi zadanie w terminie:

- Działa tylko przy otwartej aplikacji. Termin, który minął przy zamkniętej aplikacji albo gdy trwała Twoja rozmowa dłużej niż 10 minut, **nie jest nadrabiany**: zadanie dostaje status „Pominięto”, a cykliczne czeka na następny termin.
- Zadanie z **folderem pracy** działa w trybie autonomicznym, pod zgodami z Ustawień (diagnostyka, polecenia powłoki, SSH, przeglądarka) i z blokadą poleceń destrukcyjnych. Zlecenia dla innych agentów i zmiany konfiguracji zawsze czekają na Ciebie. Zadanie bez folderu to zwykła rozmowa bez dostępu do komputera.
- Gdy zadanie zatrzyma się na karcie wymagającej Twojej zgody, dostaje status **„Czeka na zgodę”** i zapala się kropka przy „Harmonogram”. Otwórz rozmowę zadania, żeby zatwierdzić albo odrzucić.
- Zadania uruchamiają się po jednym. Dopóki trwa zadanie automatyczne, nie wyślesz wiadomości w czacie.
- Przełącznik ustawiasz tylko w interfejsie. Most MCP, CLI `--api`, import pakietu konfiguracji ani model w karcie `app_config` nie mogą go włączyć, a zmiana treści zadania automatycznego z tych ścieżek wyłącza jego automat.
- **Polecenia groźne czekają na Ciebie (pole „Pytaj o zgodę przy poleceniach groźnych”):** poza destrukcyjnymi (rekurencyjne usuwanie, force push, DROP, formatowanie) zgody wymagają polecenia, które **wysyłają dane poza komputer** (`curl` z `-d`/`-F`/`-T`/`-X POST`, `wget --post-*`, `Invoke-RestMethod -Body`, `scp`/`rsync` na zdalny cel, `nc`, `socat`, poczta, `rclone`, `aws s3 cp` do chmury, `docker push`, `npm`/`cargo publish`, `requests.post`…), **pobierają i uruchamiają kod z sieci** (`curl … | sh`, `iwr … | iex`, `bash <(curl …)`, `eval "$(curl …)"`) oraz **czytają klucze i poświadczenia** (`~/.ssh` bez kluczy publicznych, `~/.aws`, `~/.kube`, `.env`, `.netrc`, `*.pem`/`*.key`, `secret.key`, baza Quaestora). To dotyczy też odczytów diagnostycznych takich ścieżek (zawartość trafiłaby do modelu). Zwykłe `curl` bez wysyłania danych, `git push` (bez force), `ssh host polecenie` czy `curl … | jq` działają automatycznie. To heurystyka, nie piaskownica: nie wyłapie kodu pobranego w jednym kroku i uruchomionego w drugim.
- **Walidacja i zatrzymywanie błędnych zadań:** przy każdym kroku zegara i po starcie aplikacji Quaestor sprawdza zadania. Zadanie z błędnym wyrażeniem cron, nieznanym cyklem lub dostawcą, pustą nazwą albo treścią, nieprawidłowym terminem albo nieistniejącym folderem pracy jest **zatrzymywane**: dostaje status „Błąd”, zostaje wyłączone, powód widać przy zadaniu, trafia do dziennika (kategoria `jobs`, akcja `validate`) i pokazuje się w powiadomieniu. Pozostałe zadania działają dalej. Po poprawieniu i zapisaniu zadania powiadomienie znika.
- **Minimalny odstęp:** zadanie automatyczne z cronem nie może uruchamiać się częściej niż co 15 minut (liczy się najkrótszy odstęp z najbliższych terminów, więc `*/10 * * * *` albo `0,5 * * * *` zostaną odrzucone). Zadanie bez automatu może mieć dowolny cron.
- **Powiadomienia (prawy górny róg):** po starcie aplikacji pojawia się przegląd harmonogramu: zadania z błędem, pominięte i czekające na Ciebie oraz podsumowanie aktywnego automatu z najbliższym terminem. Podczas pracy dochodzą powiadomienia o starcie wyniku zadania automatycznego (zakończone, czeka na zgodę, błąd) i o pominiętych terminach. Błędy i ostrzeżenia zostają, dopóki ich nie zamkniesz albo nie naprawisz problemu; informacje znikają same po ok. 12 s.
- **Uszkodzone ustawienia trybu autonomicznego:** jeśli zapisany JSON ustawień jest uszkodzony albo ma wartości spoza dozwolonych zakresów, Quaestor niczego nie zgaduje i nie podstawia wartości domyślnych (są bardziej permisywne niż Twoje): tryb autonomiczny nie startuje, a w powiadomieniu i w Ustawienia → Tryb autonomiczny widać komunikat z przyciskiem **Przywróć ustawienia domyślne**.
