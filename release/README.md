# Pobieranie Quaestora 0.5.1

| Plik | Przeznaczenie |
| --- | --- |
| [Quaestor-windows-x64-portable.zip](https://github.com/SiqsNet/questor/raw/refs/heads/main/release/Quaestor-windows-x64-portable.zip) | Pełna paczka Windows x64: program, Node.js, most przeglądarki, Playwright i dokumentacja. |
| [Quaestor.exe](https://github.com/SiqsNet/questor/raw/refs/heads/main/release/Quaestor.exe) | Sam program Windows x64 do ręcznej podmiany w kompletnej instalacji. |
| [Quaestor_0.5.1_amd64.deb](https://github.com/SiqsNet/questor/raw/refs/heads/main/release/Quaestor_0.5.1_amd64.deb) | Gotowy pakiet Ubuntu/Debian amd64. |
| [SHA256SUMS](SHA256SUMS) | Sumy SHA-256 trzech powyższych plików. |

## Windows

Kompilacja publiczna z 11.12.2026, ze źródeł w tym repozytorium. Build: `0.5.1+1796974229101`, schemat danych: `26`. Ścieżki środowiska kompilacji zastąpiono neutralnymi ścieżkami wbudowanymi w EXE.

Pobierz ZIP, wypakuj katalog `Quaestor` i uruchom `Quaestor.exe`. Instalator nie jest potrzebny. Pozostaw `browser-runtime` i `docs` obok EXE. Wymagany jest Windows x64 z WebView2. Przeglądarka agenta wymaga lokalnej instalacji Edge lub Chrome; integracje Claude Code i Codex wymagają ich osobnej instalacji i logowania.

Paczka nie zawiera bazy, rozmów, profilu ani poświadczeń. Przy uruchomieniu aplikacja korzysta z lokalnego profilu użytkownika. Samodzielnie skonfiguruj wybranych dostawców AI.

Jeżeli pobierasz sam EXE, zamknij aplikację i używające jej adaptery MCP przed podmianą pliku. Zastąp `Quaestor.exe` w istniejącym kompletnym katalogu aplikacji.

## Motywy kolorystyczne

[Folder theme](../theme/README.md) zawiera 12 wtyczek JSON, każdą z paletą ciemną i jasną. Są także w katalogu theme pełnej paczki ZIP. Importuj wybrany plik w ustawieniach wtyczek Quaestora.

## Linux

Kod programu w DEB pochodzi z gotowej kompilacji z 16.11.2026. Przy przygotowaniu publicznej kopii metadane wydawcy zastąpiono `SiqsNet`; binaria i pozostałe pliki pakietu zachowano bez zmian i zweryfikowano ich sumy. Pakiet nie obejmuje wszystkich późniejszych zmian źródeł z `main`.

```bash
sudo apt install ./Quaestor_0.5.1_amd64.deb
```

Pakiet deklaruje zależności GTK 3 i WebKitGTK 4.1 oraz zaleca Node.js i OpenSSH. Szczegóły: [instrukcja Linux](../SourceQuestor/README-LINUX.md).

## Integralność pobranych plików

W PowerShell:

```powershell
Get-FileHash .\Quaestor-windows-x64-portable.zip -Algorithm SHA256
```

Na Linuksie:

```bash
sha256sum Quaestor_0.5.1_amd64.deb
```

Porównaj wynik z odpowiednim wpisem w [SHA256SUMS](SHA256SUMS).
