# Wtyczki Quaestor

Wtyczka to jeden plik `.json`. Instalujesz go w **Ustawienia → Wtyczki** przyciskiem „Zainstaluj wtyczkę…” albo przeciągając plik do tej sekcji. Aplikacja zapisuje wtyczkę w swojej bazie, więc pliku nie trzeba potem trzymać. Wtyczki trafiają do kopii bazy i do eksportu konfiguracji (sekcja „Wtyczki”).

Gotowe wtyczki w tym folderze:
- `theme-quaestor.quaestor.json`: motyw w kolorach logotypu (pomarańcz i granat),
- `lang-en.quaestor.json`: angielski interfejs,
- `theme-zed-one.quaestor.json`: **Zed One**, czyli One Dark / One Light (niebieski akcent `#74ADE8` / `#3F5BD0`),
- `theme-zed-ayu.quaestor.json`: **Zed Ayu**, czyli Ayu Mirage / Ayu Light (bursztynowy akcent `#FFCC66` / `#9A5600`),
- `theme-zed-gruvbox.quaestor.json`: **Zed Gruvbox**, czyli Gruvbox Dark / Light (ciepłe tło, akcent aqua `#83A598` / `#076678`),
- `theme-jb-fleet.quaestor.json`: **Fleet**, czyli grafitowy tryb ciemny i czysto biały jasny, w stylu JetBrains Fleet (niebieski akcent `#7AA2FF` / `#2556D4`).

Palety Zed i Fleet są odtworzone na własny użytek (nie kopiują plików motywów tych edytorów) i dopasowane do tokenów Quaestora. Kontrast sprawdza `python3 .tools/theme-contrast.py [plik.json]`: tekst 7:1, tekst pomocniczy i akcent 4,5:1, statusy na własnym tle 4,5:1. Cztery nowe motywy przechodzą bez wyjątków; część starszych ma pojedyncze wartości `--muted`/`--faint` na ciemniejszych tłach lekko poniżej 4,5:1.

Motywy `Quaestor`, `Zed One`, `Zed Ayu`, `Zed Gruvbox`, `Fleet`, `Darkfleet`, `Graphite Mint`, `Soft Slate`, `Midnight Blue`, `Paper Sand`, `Sage Stone` i `Mist Blue` zawierają pełne palety **light i dark** (po 21 tokenów). Zmiana trybu Jasny / Ciemny / Systemowy przełącza paletę wybranego motywu. Zaktualizowaną wtyczkę zaimportuj ponownie — zachowano jej identyfikator i wersję. Pliki do importu są także bezpośrednio w katalogu `Wydanie`.

## Wspólne pola

| pole | wymagane | opis |
|---|---|---|
| `format` | tak | zawsze `1` |
| `id` | tak | 3–64 znaki: małe litery, cyfry, myślnik; unikalne (np. `theme-firma`, `lang-de`) |
| `type` | tak | `theme` albo `language` |
| `name` | tak | nazwa widoczna w aplikacji, do 100 znaków |
| `version` | tak | `X.Y.Z`; ponowny import tego samego `id` aktualizuje wtyczkę, a starsza wersja wymaga potwierdzenia |
| `author` | nie | do 100 znaków |
| `data` | tak | zależnie od typu, opis niżej |

Plik może mieć najwyżej 2 MB.

## Motyw (`type: "theme"`)

`data` ma paletę `light` i/lub `dark`: token → kolor (`#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `hsl()`, `hsla()`). Brakujące tokeny biorą wartość z motywu domyślnego.

Dozwolone tokeny: `--bg --sidebar --surface --surface-hover --surface-active --text --muted --faint --border --border-subtle --accent --accent-hover --accent-bg --accent-text --success --success-bg --error --error-bg --warning --warning-bg --code`.

```json
{ "format": 1, "id": "theme-wp", "type": "theme", "name": "WP", "version": "1.0.0",
  "data": { "dark": { "--accent": "#ED1C24", "--accent-bg": "#3a1416" }, "light": { "--accent": "#ED1C24" } } }
```

Motyw wybierasz w **Ustawienia → Wygląd → Motyw kolorów** albo w widgecie w stopce paska bocznego. Tryb (jasny, ciemny, systemowy) działa niezależnie.

## Język (`type: "language"`)

`data.locale` to kod języka do dat i liczb (np. `en`, `de-DE`), a `data.strings` to słownik `klucz → tekst`. Klucze pochodzą ze słownika bazowego `src/i18n/pl.json`. Najprościej skopiować `lang-en.quaestor.json`, zmienić `id`, `name`, `locale` i przetłumaczyć wartości.

- Parametry `{{nazwa}}` muszą zostać takie same jak w oryginale.
- Brakujący klucz pokazuje tekst polski.
- Klucze nieznane tej wersji aplikacji są pomijane, a aplikacja pokazuje ich listę po imporcie.
- Komunikaty z backendu (błędy, statusy agenta) i treści wysyłane do modeli zostają po polsku.

Sprawdzenie pliku przed wydaniem (z katalogu z `node_modules`): `node .tools/i18n-check.cjs docs/wtyczki/lang-xx.quaestor.json`.

## Dla deweloperów: nowy tekst w interfejsie

Dopisz klucz do `src/i18n/pl.json` i użyj `tr('klucz', { parametr })` (albo `t()` z `useTranslation`). Literówka w kluczu jest błędem `tsc`. Potem uzupełnij `lang-en.quaestor.json` i uruchom `i18n-check`. Narzędzie `.tools/i18n-extract.cjs` wyciąga teksty z pliku automatycznie (`list` / `apply`).
