## Pobieranie

**Quaestor 0.5.1**

| System | Pobierz | Kompilacja |
| --- | --- | --- |
| Windows x64 | **[Pełna paczka portable ZIP](https://github.com/SiqsNet/questor/raw/refs/heads/main/release/Quaestor-windows-x64-portable.zip)** | 11.12.2026 |
| Windows x64 | [Sam plik Quaestor.exe](https://github.com/SiqsNet/questor/raw/refs/heads/main/release/Quaestor.exe) | 11.12.2026 |
| Ubuntu / Debian amd64 | **[Pakiet DEB](https://github.com/SiqsNet/questor/raw/refs/heads/main/release/Quaestor_0.5.1_amd64.deb)** | 16.11.2026 |

**Windows:** pobierz i wypakuj ZIP, następnie uruchom `Quaestor.exe`. Zachowaj katalogi `browser-runtime` i `docs`. Sam EXE jest dostępny do ręcznej podmiany w kompletnej instalacji; obsługa przeglądarki wymaga runtime’u z ZIP. Wymagany WebView2.

**Linux:** pobierz DEB i zainstaluj przez `sudo apt install ./Quaestor_0.5.1_amd64.deb`. Jest to starsza gotowa kompilacja, która nie obejmuje wszystkich późniejszych zmian w kodzie `main`.

[Sumy kontrolne SHA-256](release/SHA256SUMS) · [Pliki i instrukcja pobierania](release/README.md) · **[12 motywów kolorystycznych](theme/README.md)**

**Aktualizacja Windows 11.12.2026:** poprawione definicje narzędzi OpenAI (strict JSON Schema), szczegółowe komunikaty błędów API oraz obsługa opcjonalnych pól. [Opis zmian](docs/ZMIANY.md).

---

<p align="center">
  <img src="assets/quaestor.png" alt="Quaestor" width="96" />
</p>

<h1 align="center">Quaestor</h1>

<p align="center"><strong>Rozmawiaj z AI. Pracuj na plikach i serwerach. Sprawdzaj, co wykonuje agent.</strong></p>

<p align="center">Aplikacja desktopowa łącząca dostawców AI, lokalnych agentów, terminal SSH i pamięć projektu.</p>

<p align="center">
  <a href="#pobieranie">Pobieranie</a> ·
  <a href="#szybki-start">Szybki start</a> ·
  <a href="#zobacz-aplikację">Zrzuty ekranu</a> ·
  <a href="#jak-działa-quaestor">Architektura</a> ·
  <a href="docs/FUNKCJE.md">Funkcje</a> ·
  <a href="#pytania-i-odpowiedzi">FAQ</a>
</p>

<p align="center">Windows x64 · Linux x64 · Tauri 2 · Rust · React · SQLite · MCP</p>

> **Zrzuty demonstracyjne.** Zrzuty przedstawiają rzeczywisty interfejs aplikacji z demonstracyjnymi danymi i atrapą backendu. Nazwy hostów, odpowiedzi AI oraz statystyki na obrazach są przykładowe. Obrazy nie przedstawiają prywatnej konfiguracji.

![Czat i terminal obok siebie](assets/chat-terminal.png)

## Po co Quaestor

Jedno zadanie często wymaga rozmowy z modelem, odczytania skryptu, sprawdzenia serwera i powrotu do wcześniejszych ustaleń. Quaestor zbiera te elementy w jednym oknie. Wybierasz wykonawcę, wskazujesz folder lub terminal, określasz zasady wykonywania działań i obserwujesz postęp.

Możesz korzystać z OpenAI, OpenRouter i zgodnego AI Proxy, a także z zainstalowanych lokalnie Claude Code i Codexa. Rozmowa ma własnego dostawcę, folder roboczy i historię. Zmiana wykonawcy nie wymaga zakładania osobnej biblioteki materiałów.

Quaestor jest klientem i środowiskiem pracy dla agentów. Dostęp do modeli, konta dostawców oraz opłaty za ich usługi organizujesz oddzielnie.

## Co możesz zrobić

| Obszar | Możliwości |
| --- | --- |
| **Rozmowy z AI** | Wybór dostawcy, Markdown i kod, załączniki, zapisane prompty, foldery rozmów, eksport. |
| **Praca lokalna** | Odczyt i diagnostyka plików, polecenia PowerShell lub bash, podgląd propozycji i wyników. |
| **Terminal SSH** | Profile i grupy, terminal w oknie lub obok czatu, udostępnienie agentowi, kopiowanie zaznaczenia. |
| **Claude Code i Codex** | Integracja z lokalnymi programami, karty zgód, podgląd pracy, pytania do użytkownika i zatrzymanie. |
| **Skille i referencje** | Import plików i folderów, wyszukiwanie oraz odczyt potrzebnych materiałów na żądanie. |
| **Pamięć** | Pamięć użytkownika i projektu oraz osobna kategoria wniosków zapisanych po zadaniach. |
| **Zadania AI** | Postęp, oś zdarzeń, korekta kierunku, analizy w tle, limity i opcjonalny plan etapów. |
| **Automatyzacja** | Harmonogram jednorazowy, cykliczny i cron, z opcjonalnym uruchamianiem przy otwartej aplikacji. |
| **MCP i CLI** | Podłączanie zewnętrznych narzędzi MCP i udostępnianie API Quaestora innemu klientowi. |
| **Koszty i kontekst** | Statystyki tokenów, lokalny cennik OpenAI, budżety oraz kompresja starszej historii. |
| **Aktualizacje Windows** | Pobieranie zmienionych plików w tle, podpisane wydania, restart wybrany przez użytkownika. |
| **Wygląd** | Motywy, wtyczki językowe, własny lub systemowy pasek tytułu, skala całego UI i regulowany podział czat–terminal. |

Pełny opis i ograniczenia: [katalog funkcji](docs/FUNKCJE.md).

## Szybki start

### Windows

1. Pobierz [pełną paczkę Windows portable](https://github.com/SiqsNet/questor/raw/refs/heads/main/release/Quaestor-windows-x64-portable.zip), wypakuj ją i uruchom `Quaestor.exe`. Zachowaj strukturę katalogów — oprócz EXE wydanie zawiera pliki potrzebne m.in. do obsługi przeglądarki.
2. W **Ustawieniach → Konfiguracja AI** skonfiguruj wybranego dostawcę. Jeśli używasz lokalnego agenta, przejdź do sekcji **Claude Code** albo **Codex** i wskaż jego instalację.
3. Utwórz rozmowę i wybierz wykonawcę. Do zwykłej rozmowy wystarcza tryb **Czat**. Do pracy na plikach wybierz **Agent lokalny** i istniejący folder roboczy.
4. Zacznij od odczytu i propozycji zmiany. Przejrzyj kartę działania przed zatwierdzeniem. Tryb autonomiczny włącz dopiero po sprawdzeniu jego zgód i budżetów.

Przykład pierwszego zadania:

```text
Przejrzyj pliki w tym folderze. Wyjaśnij, jak działa projekt,
wskaż miejsca wymagające poprawy i zaproponuj sposób weryfikacji.
Na tym etapie nie modyfikuj plików.
```

Do pracy na Windows potrzebne są WebView2 oraz odpowiednie narzędzia dla danej funkcji: np. OpenSSH do połączeń SSH, przeglądarka do automatyzacji WWW, osobno zainstalowany Claude Code lub Codex do integracji z tymi agentami.

### Linux

Projekt ma także build dla Ubuntu/Debian x64 w formacie `.deb`. Korzysta z WebKitGTK, systemowego OpenSSH i systemowego Node.js. Windows i Linux różnią się obsługą powłok, sekretów i lokalnego IPC; nie wszystkie możliwości są identyczne. [Uruchomienie i budowanie](docs/URUCHOMIENIE.md).

## Zobacz aplikację

### Czat i terminal w jednym widoku

Przypnij terminal po prawej stronie. Przeciągnij granicę, żeby przeznaczyć więcej miejsca na kod lub rozmowę. Rozmiar tekstu terminala regulujesz niezależnie od czatu.

![Czat z przypiętym terminalem](assets/chat-terminal.png)

### Skille, dokumentacja i pamięć lokalna

Metodyka pracy, materiały źródłowe i wnioski z wcześniejszych zadań mają osobne kategorie. Sam import dużej biblioteki nie oznacza wysłania wszystkich plików w każdym zapytaniu.

![Biblioteka materiałów](assets/biblioteka.png)

### Interfejs dopasowany do Twojego ekranu

Wybierz motyw i pasek tytułu. Powiększ całą aplikację, łącznie z menu i przyciskami, albo zmień tylko rozmiar tekstu czatu.

![Ustawienia wyglądu i rozmiaru UI](assets/wyglad.png)

### Widoczny przebieg pracy

Panel zadań pokazuje stan pracy i zdarzenia. Możesz przekazać korektę kierunku lub zatrzymać zadanie. Zatrzymanie nie cofa wcześniej wykonanych operacji.

![Panel zadań AI](assets/zadania.png)

### Aktualizacja w wybranym momencie

Wskaźnik w prawym górnym rogu informuje o nowym wydaniu. Program pobiera zmienione pliki w tle; instalację uruchamiasz po zakończeniu pracy. Kanał wymaga opublikowania podpisanego wydania przez wydawcę.

![Okno aktualizacji — dane demonstracyjne](assets/aktualizacje.png)

## Przykładowe zastosowania

**Przegląd i edycja skryptu.** Wskaż folder projektu albo udostępnij terminal. Poproś o odczyt skryptu, sprawdzenie zależności, proponowaną różnicę i kontrolę składni. Zatwierdź dopiero właściwą zmianę.

**Diagnostyka serwera.** Otwórz zapisany profil SSH, połącz się i udostępnij sesję rozmowie. Agent korzysta z tego terminala, a wynik pozostaje widoczny. Określ, które polecenia mają wymagać Twojej zgody.

**Powtarzalny raport.** Przygotuj prompt i ustaw harmonogram. Wybierz tryb wykonania oraz limity. Automatyczne uruchomienia wymagają działającej aplikacji; zadania zatrzymane na zgodzie wracają do Ciebie.

**Stała metodyka pracy.** Zaimportuj skill i dokumentację projektu. Wywołaj skill przez `/nazwa` w obsługiwanej rozmowie albo wskaż go w zadaniu. Pamięć projektu może zachować zaakceptowane ustalenia między rozmowami.

## Jak działa Quaestor

```mermaid
flowchart TB
  UI[Okno aplikacji · React] --> IPC[Tauri IPC]
  IPC --> CORE[Backend Rust · zadania, zgody, kontekst]
  CORE --> DB[(Lokalna baza SQLite)]
  CORE --> API[OpenAI · OpenRouter · AI Proxy]
  CORE --> AGENTS[Claude Code · Codex]
  CORE --> TOOLS[Powłoka · SSH · HTTP · przeglądarka]
  CORE --> MCP[Klient i serwer MCP]
  MCP --> EXT[Zewnętrzne narzędzia i klienci]
```

Dla wbudowanego agenta propozycja działania jest walidowana i trafia do polityki zgód. Po wykonaniu zapisywany jest wynik. Kolejny krok otrzymuje kontekst zadania, z uwzględnieniem dostępnego budżetu. Integracje Claude Code i Codexa korzystają z własnych protokołów i poświadczeń tych programów.

Historia i ustawienia są przechowywane lokalnie w SQLite. Zapytania i wybrane materiały trafiają do używanego dostawcy modelu. „Lokalna aplikacja” nie oznacza, że odpowiedzi powstają bez wysyłania danych do usług AI. [Architektura i przepływ danych](docs/ARCHITEKTURA.md).

## Podłącz Quaestora przez MCP

Uruchom aplikację, otwórz ustawienia MCP i skopiuj konfigurację dla klienta. Na Windows adapter korzysta ze STDIO i lokalnego mostu do działającego okna:

```json
{
  "mcpServers": {
    "Quaestor": {
      "command": "C:\\Programy\\Quaestor\\Quaestor.exe",
      "args": ["--mcp"]
    }
  }
}
```

Ścieżkę zastąp rzeczywistym miejscem instalacji. Named pipe nie jest adresem HTTP do wklejenia do klienta. Dostępne operacje sprawdzisz też z PowerShell:

```powershell
$exe = 'C:\Programy\Quaestor\Quaestor.exe'
& $exe --api api_info | Out-String
& $exe --api list | Out-String
```

Przez API można m.in. odczytywać rozmowy, zarządzać promptami i przenosić wybrane ustawienia. Uprawnienia zapisu są konfigurowane osobno. API nie zastępuje wszystkich zgód w GUI i nie służy do eksportowania haseł czy kluczy dostawców.

## Pytania i odpowiedzi

**Czy Quaestor zawiera modele lub abonament?** Nie. To klient. Korzystasz z własnego dostępu do wybranego API albo z lokalnej instalacji i logowania obsługiwanego agenta.

**Czy muszę używać AI Proxy?** Nie. Możesz skonfigurować bezpośrednie OpenAI lub OpenRouter albo lokalny program Claude Code/Codex. Ich dostępność i rozliczenia zależą od Twojej konfiguracji.

**Czy cała biblioteka jest dołączana do każdego promptu?** Nie. Agent otrzymuje ograniczony katalog i może wyszukiwać oraz odczytywać potrzebne materiały. Przypięte materiały i wybrany tryb mają znaczenie dla doboru kontekstu. Budżety są konfigurowalne.

**Czy koszty w aplikacji są rachunkiem od dostawcy?** Nie zawsze. Aplikacja rozróżnia wartości raportowane od szacowanych według lokalnego cennika. Szacunki są oznaczane `≈`; brak stawki lub danych może oznaczać brak kosztu. Abonament lokalnego agenta nie jest automatycznie przeliczany na opłatę za zadanie.

**Czy tryb autonomiczny daje agentowi odizolowaną piaskownicę?** Nie. Polecenia działają z uprawnieniami uruchomionego procesu lub konta SSH. Zgody, budżety i wykrywanie ryzykownych poleceń ograniczają przebieg pracy, ale nie zastępują izolacji systemowej.

**Czy harmonogram działa po zamknięciu programu?** Nie. Automatyczne zadania są obsługiwane przez działającą aplikację, zgodnie z regułami terminów i pomijania zaległych uruchomień.

**Czy można bezpiecznie przejąć terminal od agenta?** Podczas aktywnej pracy aplikacja ostrzega przed przejęciem. Po potwierdzeniu połączenie SSH pozostaje otwarte, lecz agent traci dostęp do tej sesji. Kopiowanie zaznaczenia nie wymaga przejęcia.

## Budowanie ze źródeł

Frontend: React, TypeScript i Vite. Backend: Rust i Tauri 2. Dane: SQLite. Terminal: xterm z ConPTY na Windows lub PTY na Linux.

Układ obecnych źródeł:

```text
SourceQuestor/
  src/                 interfejs React
  src-tauri/src/       backend Rust
  browser-runtime/     most przeglądarki
  docs/                instrukcje użytkownika
  build.ps1            testy i build Windows
  build-linux.sh       build Linux
```

Instrukcje, wymagania i testy: [budowanie i uruchamianie](docs/URUCHOMIENIE.md). Skrypty projektu nie wymagają wysyłania prawdziwych promptów do sprawdzenia podstawowego builda.

## Dokumentacja

- [Funkcje i ograniczenia](docs/FUNKCJE.md)
- [Pierwsze uruchomienie i build](docs/URUCHOMIENIE.md)
- [Architektura i dane](docs/ARCHITEKTURA.md)
- [Prywatność i granice zaufania](docs/PRYWATNOSC.md)
- [Zrzuty ekranu i sposób odtworzenia](docs/ZRZUTY.md)

## Zgłaszanie błędów

Do opisu dołącz system, wersję/build, kroki odtworzenia i oczekiwany rezultat. Usuń z materiałów diagnostycznych klucze API, hasła, prywatne hosty i treść poufnych rozmów. Nie dołączaj całej bazy profilu do publicznego zgłoszenia.

## Licencja

Kod jest publicznie dostępny, ale projekt nie ma obecnie nadanej licencji na jego wykorzystywanie, modyfikację i redystrybucję. Zależności oraz zewnętrzne narzędzia zachowują własne warunki licencyjne.
