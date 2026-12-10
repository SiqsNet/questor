# Quaestor na Linuksie (Ubuntu/Debian x64)

## Instalacja pakietu

```bash
sudo apt install ./Wydanie/Quaestor_0.5.1_amd64.deb
```

`apt` sam doinstaluje zależności (`libwebkit2gtk-4.1-0`, `libgtk-3-0`) i polecane pakiety (`nodejs`, `openssh-client`).
Aplikacja pojawi się w menu jako **Quaestor**. Z terminala uruchomisz ją poleceniem `Quaestor`.

Opcjonalnie:
- **Agent lokalny** domyślnie używa basha. PowerShell 7 jest opcjonalny (Ustawienia → Praca lokalna): `sudo snap install powershell --classic` albo pakiet `powershell` z repozytorium Microsoft.
- **Claude Code** (dostawca rozmowy i wykonawca zleceń) wymaga zainstalowanego i zalogowanego `claude` (`claude /login`). Szukany jest w `PATH`, `~/.local/bin`, `~/.claude/local`, `~/.npm-global/bin`, `/usr/local/bin`, `/usr/bin`. Opis: [docs/claude-code.md](docs/claude-code.md).
- **Przeglądarka agenta** wymaga Microsoft Edge albo Google Chrome oraz `nodejs`.

Odinstalowanie: `sudo apt remove quaestor`. Dane zostają w `~/.local/share/Quaestor/`.

## Czym Linux różni się od Windows

| Obszar | Windows | Linux |
|---|---|---|
| Dane | `%LOCALAPPDATA%\Quaestor` | `$XDG_DATA_HOME/Quaestor` (domyślnie `~/.local/share/Quaestor`) |
| Sekrety (tokeny, hasła) | DPAPI konta Windows | ChaCha20-Poly1305, klucz w `secret.key` (0600) w katalogu danych |
| Agent lokalny | Windows PowerShell 5.1 / pwsh 7, Job Object | bash (domyślnie, „Automatycznie”) albo pwsh 7 do wyboru w Ustawieniach → Praca lokalna; osobna grupa procesów (timeout zabija całą grupę) |
| Most MCP (`--mcp`) | named pipe | gniazdo Unix w `$XDG_RUNTIME_DIR` (0600, sprawdzany UID drugiej strony) |
| Serwer MCP STDIO | pełna ścieżka do `.exe` | pełna ścieżka do pliku wykonywalnego |
| Przeglądarka agenta | Edge + dołączony `node.exe` | Edge, a gdy go brak Chrome; systemowy `node` |
| Terminal SSH w oknie | ConPTY + `ssh.exe` | PTY + `/usr/bin/ssh` (pakiet `openssh-client`); okno z maksymalizacją, pełnym ekranem i zmianą rozmiaru, Ctrl+Shift+C/V; klucz nowego hosta zapamiętywany w `~/.ssh/known_hosts` przy pierwszym połączeniu |
| Terminal lokalny | ConPTY: PowerShell 7 albo Windows PowerShell | PTY: bash (`/bin/bash`) albo PowerShell 7 (`pwsh` z pakietu, snapa lub `/opt/microsoft`) |
| OCR zrzutów dla AI Proxy | WinRT | **jeszcze niedostępny** |

Klucz `secret.key` chroni sekrety w kopii bazy i eksporcie. Nie chroni ich przed innym procesem na tym samym koncie, który jest w stanie odczytać katalog danych. Pod tym względem jest słabszy od DPAPI. Kopia bazy przeniesiona na inny komputer nie odszyfruje tokenów bez tego pliku.

## Budowanie

Jednorazowo:

```bash
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev \
  librsvg2-dev libayatana-appindicator3-dev libssl-dev libxdo-dev rsync
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
npm i -g pnpm@11.25.0 --prefix ~/.local
```

Build:

```bash
cd Quaestor
./build-linux.sh            # testy Rust + .deb
./build-linux.sh --no-tests # sam .deb
```

Skrypt kopiuje źródła do `.linux-build/` i tam instaluje zależności. `node_modules` w repo pochodzi z Windows i zawiera tylko binarki win32 esbuild/rollup, więc skrypt go nie używa. Gotowy pakiet ląduje w `Wydanie/Quaestor_<wersja>_amd64.deb`.

Szybkie sprawdzenie backendu bez pakietu: `cd src-tauri && cargo test`. Testy `runner` i `mcp_client` wymagają `pwsh`.
