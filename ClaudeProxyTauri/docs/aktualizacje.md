# Aktualizacje aplikacji z WWW

Quaestor portable na Windows sprawdza kanał `https://pomoclider.pl/questor/`. W prawym górnym rogu znajduje się przycisk **Aktualizacje aplikacji**. Nowe wydanie otrzymuje wyróżnienie; pobrane i zweryfikowane pliki czekają na wybrany przez użytkownika restart.

## Korzystanie

1. Sprawdzenie działa w tle po uruchomieniu, a następnie co cztery godziny. Nowsze podpisane wydanie jest automatycznie pobierane w tle. **Sprawdź teraz** pozwala dodatkowo wykonać kontrolę od razu. Błąd połączenia nie przerywa rozmowy.
2. **Pobierz aktualizację** pobiera wyłącznie pliki różniące się od lokalnej instalacji. Pobieranie nie uruchamia nowego programu i może działać podczas pracy agenta.
3. Gdy pliki są gotowe, zakończ zadania, rozstrzygnij oczekujące zgody, zamknij połączone terminale i przeglądarkę agenta. Następnie wybierz **Zainstaluj i uruchom ponownie**.
4. Program tworzy kopię bazy, zamyka swoje okno i uruchamia osobny proces podmiany. Nowa wersja musi uruchomić backend, interfejs i potwierdzić gotowość. Do tego czasu harmonogram i wznawianie zadań są wstrzymane.

Gotowa aktualizacja jest pamiętana pomiędzy uruchomieniami. Po ponownym starcie jej podpis i pliki są sprawdzane. Samo znalezienie nowej wersji nie powoduje restartu. Połączenia SSH nie są siłowo przerywane w celu instalacji.

Mechanizm wymaga prawa zapisu do katalogu aplikacji. Nie podnosi automatycznie uprawnień. Procesy korzystające z plików, np. adapter `--mcp`, mogą zablokować podmianę; w takim przypadku poprzednie pliki są przywracane, a przyczyna pozostaje w wyniku aktualizacji.

## Numer wersji i numer kompilacji

Numer produktu pozostaje zgodny z `Cargo.toml`, np. `0.5.1`. Każda nowa kompilacja ma dodatkowy liczbowy identyfikator, domyślnie czas UTC w milisekundach. Przykładowa zawartość `version.txt`:

```text
0.5.1+1795900000000
```

To przykład, nie identyfikator aktualnie opublikowanego wydania. Prawdziwy plik tworzy skrypt publikacyjny. Wydanie z tym samym lub starszym numerem kompilacji nie jest proponowane jako aktualizacja. Zapobiega to pętli i przypadkowemu powrotowi do starego pliku na serwerze. Weryfikowany jest także poziom schematu bazy.

Metadane gotowego EXE można odczytać bez otwierania okna i bez dostępu do modelu:

```powershell
& '..\Wydanie\Quaestor.exe' --update-info | Out-String
```

## Struktura strony

Serwer jest statyczny; PHP ani baza po stronie WWW nie są potrzebne.

```text
/questor/
  version.txt
  update.json
  update.sig
  files/
    0.5.1+1795900000000/
      Quaestor.exe
      README.md
      browser-runtime/...
      docs/...
```

- `version.txt` to krótki wskaźnik bieżącej kompilacji.
- `update.json` zawiera wersję, identyfikator kompilacji, platformę, schemat, opis i pełną listę plików z rozmiarami, SHA256 oraz względnymi adresami.
- `update.sig` jest podpisem Ed25519 dokładnych bajtów `update.json`.
- `files/` zawiera niezmienne pliki kolejnych kompilacji. Klient pobiera z nich tylko potrzebne pozycje.

Klient wymaga HTTPS, nie podąża za przekierowaniami kanału i nie przyjmuje z manifestu poleceń do wykonania. Klucz publiczny jest częścią aplikacji, nie jest pobierany ze strony razem z podpisem. Sama suma SHA256 nie zastępuje podpisu — podmieniony manifest nie może sam ustanowić nowego zaufanego klucza.

## Przygotowanie plików do wgrania

Po zbudowaniu kompletnego `Wydanie`, z katalogu `ClaudeProxyTauri`:

```powershell
node .\scripts\prepare-update.cjs --release ..\Wydanie --out ..\Aktualizacje-WWW\questor
```

Opcjonalny plik opisu zmian przekazuje się przez `--notes`. Skrypt odczytuje metadane EXE, sprawdza zgodność klucza, oblicza sumy plików, tworzy podpis i sam go weryfikuje. Nie wysyła niczego do Internetu. Odmawia ponownego wykorzystania tego samego identyfikatora kompilacji dla innych plików.

Jeśli publikujesz zmianę wyłącznie plików pomocniczych, przygotuj także nowy identyfikator kompilacji, np. przed buildem:

```powershell
$env:QUAESTOR_BUILD_ID = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
.\build.ps1
```

Wgraj na serwer w kolejności: pliki `files/`, manifest i podpis, a **na końcu `version.txt`**. Wskaźnik wersji najlepiej zastąpić przez zmianę nazwy pliku tymczasowego. Nie formatuj ani nie minimalizuj podpisanego JSON po wygenerowaniu. Wyłącz trwałe cache dla `version.txt`, `update.json` i `update.sig`; katalogi kompilacji mogą być cache'owane.

## Klucz wydawcy

Prywatny klucz publikacyjny jest przechowywany lokalnie w:

```text
%LOCALAPPDATA%\QuaestorPublisher\update-signing-key.pem
```

Dostęp do tego pliku ograniczono do konta użytkownika. Klucz nie jest częścią źródeł, wydania, plików WWW ani standardowej kopii na pendrive. Skrypt może przyjąć inną lokalizację przez `--key`. Zachowaj osobną chronioną kopię klucza — bez niego nie da się podpisać przyszłej aktualizacji dla instalacji ufających obecnemu kluczowi publicznemu.

Do źródeł trafia wyłącznie publiczny `src-tauri/update-public-key.txt`. Zmiana zaufanego klucza lub kanału wymaga świadomego przygotowania nowego wydania; nie wystarczy podmienić pliku na WWW.

## Kopie i diagnostyka

Kopie SQLite pozostają w katalogu `Kopie` profilu. Pobrane pakiety, potwierdzenia uruchomienia i `last-result.json` są w `Updates` profilu. Poprzednie pliki programu pozostają w jego katalogu `.quaestor-update-…`. Nie są pakowane do nowych źródeł ani na stronę.

Przy błędzie podmiany partii poprzednie pliki są przywracane. Przy nieudanym starcie nowego programu odtwarzana jest także kopia bazy, a stan po nieudanym starcie zachowywany jest do diagnostyki. Nie należy ręcznie usuwać kopii ani cache w trakcie instalacji.

Aktualizator nie usuwa samowolnie nieznanych plików użytkownika z katalogu aplikacji. Zmiana obejmuje tylko dozwolone pliki programu z podpisanego manifestu. Każdy plik podmieniany jest atomowo; cała partia ma mechanizm wycofania błędów procesu, nie deklarację odporności na dowolną awarię dysku lub zasilania.

## Platformy i zakres

Ta implementacja dotyczy wydania portable Windows x64. Linux nadal aktualizowany jest pakietem systemowym. Standardowy [updater Tauri](https://v2.tauri.app/plugin/updater/) używa na Windows instalatorów MSI/NSIS; tutaj zachowano obecny model portable i aktualizację poszczególnych plików.

Nie ma publikacji automatycznej na stronie ani wysyłania klucza wydawcy do serwera. Przed pierwszą aktualizacją WWW trzeba wgrać przygotowaną zawartość katalogu `questor` na wskazany hosting.
