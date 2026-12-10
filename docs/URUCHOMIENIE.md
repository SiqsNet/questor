# Pierwsze uruchomienie i budowanie

## Gotowe wydanie Windows

Uruchom `Quaestor.exe` z kompletnego katalogu wydania. Pozostaw dołączone podkatalogi, w szczególności `browser-runtime` i dokumentację wtyczek. Nie przenoś samego EXE, jeżeli chcesz korzystać z funkcji zależnych od plików pomocniczych.

Wymagany jest Windows x64 z WebView2. Poszczególne funkcje korzystają także z systemowego OpenSSH, Windows PowerShell lub opcjonalnego PowerShell 7 i obsługiwanej przeglądarki Chromium. Claude Code i Codex instalujesz oraz uwierzytelniasz oddzielnie.

### Konfiguracja dostawcy

W Ustawieniach skonfiguruj odpowiednią integrację i wybierz model dostępny na Twoim koncie. Użyj przycisku sprawdzenia świadomie: test dostawcy lub Claude Code może wysłać żądanie. Sprawdzenie Codexa wykorzystuje handshake App Server i odczyt konta, bez zadania modelowego.

Kluczy nie wpisuj w promptach ani w plikach przeznaczonych do publikacji. Ustawienia odpowiedzi, kontekstu i biblioteki są oddzielne. Nie kopiuj cudzego identyfikatora modelu bez sprawdzenia jego dostępności u swojego dostawcy.

### SSH

Dodaj profil w sekcji sesji SSH, wprowadź host/alias i metodę logowania. Otwórz terminal w rozmowie i sprawdź połączenie. Dopiero po uzyskaniu gotowej powłoki udostępnij ją agentowi, jeśli zadanie tego wymaga. Samo zapisanie profilu nie potwierdza łączności ani poprawności logowania.

### Wygląd i klawiatura

W **Ustawieniach → Wygląd** wybierz rozmiar całego interfejsu (80–200%). Skróty: Ctrl + plus/minus i Ctrl + 0. Możesz też przytrzymać Ctrl i obracać kółkiem myszy: w górę powiększa, w dół pomniejsza. Zmiana obejmuje też menu i panele. W czacie i terminalu pozostają osobne przyciski rozmiaru ich tekstu.

Przypnij terminal po prawej, a potem przeciągnij pionowy separator. Strzałki regulują szerokość po uzyskaniu fokusu; Shift zwiększa krok. Enter lub dwuklik przywraca domyślny podział. Regulacja nie przekazuje klawiatury terminala użytkownikowi ani agentowi.

## Windows ze źródeł

Źródła frontendowe i backendowe znajdują się w `ClaudeProxyTauri`. Projekt ma skrypty dla przygotowanego toolchaina przenośnego albo systemowych Rust/MSVC Build Tools. Skrypt sprawdza dołączany Node.js w wersji 24.22.1; zależności instaluje z lockfile przez pnpm.

```powershell
Set-Location .\ClaudeProxyTauri
.\build.ps1
```

Skrypt buduje frontend, wykonuje testy Rust i kompiluje EXE. Gotowe wydanie Windows trafia do sąsiedniego katalogu `Wydanie`. Zamknij aplikację i adaptery `--mcp` korzystające z tego EXE przed podmianą. Nie zamykaj ich w trakcie aktywnego zadania.

Podstawowe kontrole osobno:

```powershell
pnpm install --frozen-lockfile
pnpm exec tsc --noEmit
node .tools/i18n-check.cjs docs/wtyczki/lang-en.quaestor.json
pnpm run build
. .\build-env.ps1
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

Zestaw testów UI korzysta z Edge i atrap Tauri. Nie wymaga prawdziwego konta modelu ani połączenia SSH. Testy live oraz `--self-test` są osobnym zakresem i mogą generować koszty.

## Linux

Przygotowany pakiet Ubuntu/Debian x64 instalujesz przez:

```bash
sudo apt install ./Quaestor_0.5.1_amd64.deb
```

Potrzebne są biblioteki GTK/WebKitGTK i odpowiednie narzędzia dla używanych funkcji. Przeglądarka wymaga systemowego Node.js i obsługiwanej instalacji Edge lub Chrome. Agent lokalny domyślnie używa bash; PowerShell 7 jest opcjonalny.

Build źródeł używa `ClaudeProxyTauri/build-linux.sh`, instaluje zależności w oddzielnej kopii `.linux-build` i tworzy `.deb`. Nie przenoś katalogu `node_modules` z Windows do środowiska Linux. Pełna lista pakietów systemowych jest w `ClaudeProxyTauri/README-LINUX.md` źródeł.

## Gdy coś nie działa

- Sprawdź dostępność modelu i poświadczenia dla konkretnego dostawcy.
- Dla agenta lokalnego wskaż istniejący folder i sprawdź wybraną powłokę.
- Dla Claude Code/Codexa sprawdź instalację CLI oraz logowanie w ich własnym środowisku.
- Dla SSH sprawdź osobno DNS/host, port, klucz hosta i logowanie.
- Dla MCP uruchom aplikację i używaj konfiguracji STDIO zamiast adresu pipe jako URL.
- Zajrzyj do logów oraz diagnostyki zadania. Limity wejścia, wyjścia, czasu i kosztu mają różne znaczenie.

Przy zgłoszeniu błędu dołącz zanonimizowany wycinek diagnostyki, a nie cały profil użytkownika.
