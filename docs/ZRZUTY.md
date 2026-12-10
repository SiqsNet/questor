# Zrzuty ekranu

Obrazy pokazują komponenty aplikacji Quaestor w przeglądarce Edge na Windows, z atrapą wywołań Tauri. Nie są projektami graficznymi ani wygenerowanymi makietami. Nie potwierdzają wykonania rzeczywistego zadania przez model ani połączenia SSH.

| Plik | Zawartość | Dane |
| --- | --- | --- |
| `assets/chat-terminal.png` | Rozmowa, Markdown, kod SQL i przypięty terminal | Przykładowy skrypt, `demo.example`, symulowany terminal. |
| `assets/biblioteka.png` | Skill, referencje i pamięć lokalna | Fikcyjne dokumenty i wnioski. |
| `assets/wyglad.png` | Wygląd, rozmiar całego UI, wybór belki | Ustawienia demonstracyjne bez kont dostawców. |
| `assets/zadania.png` | Panel zadań i przebieg pracy | Symulowane zadanie i zdarzenia, nie wynik benchmarku. |
| `assets/aktualizacje.png` | Okno gotowej aktualizacji Windows | Demonstracyjne numery kompilacji i rozmiary plików. |
| `assets/quaestor.png` | Obecny znak aplikacji | Kopia zasobu frontendu. Prawa do identyfikacji należy potwierdzić przed publikacją. |

## Odtworzenie

Sesja fotograficzna wykorzystuje lokalny Vite, obecny frontend i atrapę IPC. Procedura jest zachowana w roboczym katalogu zadania jako `ui-smoke.cjs`, z trybem `CAPTURE_DOCS=1`. Przed kolejną sesją należy sprawdzić zgodność kształtu odpowiedzi atrap z aktualnym `types.ts` i API.

Parametry obrazów: 1680 × 1100 px (okno aktualizacji: 1440 × 1000 px, odtwarzane przez scripts/updates-ui-smoke.cjs), motyw ciemny, skala UI 100%. Rzeczywisty zoom WebView2 i przełączanie natywnych dekoracji sprawdzono oddzielnie na pustym profilu Windows; te zrzuty kontrolne nie są materiałem marketingowym.

W publicznym README należy zachować informację o demonstracyjnych danych. Po każdej podmianie zdjęcia sprawdź czytelność, brak błędów UI, brak otwartego menu zasłaniającego treść i brak danych produkcyjnych.
