# Skille

Skill to metodyka pracy zapisana w folderze z plikiem `SKILL.md`. Model nie dostaje wszystkich skilli naraz: widzi tylko ich nazwy i opisy, a pełną treść wczytuje wtedy, gdy zadanie pasuje do opisu.

## Format

```markdown
---
name: przeglad-kodu
description: Przegląd kodu krok po kroku. Użyj, gdy użytkownik prosi o code review albo przegląd zmian.
---
# Przegląd kodu
1. Odczytaj zmiany…
2. Sprawdź testy…
Szczegółowa lista kontrolna: references/lista.md
```

- `name`: małe litery, cyfry i myślniki, do 64 znaków (polskie znaki są zamieniane na ASCII). Bez `name` nazwę daje katalog skilla.
- `description`: kiedy użyć skilla. To jedyna część, którą model widzi z góry, więc opisz konkretnie, w jakich sytuacjach skill pomaga. Bez opisu Quaestor bierze pierwszy akapit treści.
- `when_to_use` (opcjonalnie): dopisywane do opisu.
- `disable-model-invocation: true`: skill wywołujesz tylko Ty, poleceniem `/nazwa`; model go nie widzi.
- `user-invocable: false`: skill nie reaguje na `/nazwa`, korzysta z niego tylko model.
- Pliki towarzyszące (referencje, szablony, skrypty jako tekst) leżą w tym samym folderze lub jego podfolderach. Model czyta je na żądanie; skryptów Quaestor nie uruchamia sam, a ich uruchomienie wymaga zwykłej zgody na polecenie.

## Import i włączanie

W widoku **Skille i referencje** wybierz **Folder skilla** (cały folder z `SKILL.md`; można zaimportować folder z wieloma skillami). Import niczego nie wykonuje i zapisuje kopię w bazie. Nowy skill jest wyłączony, dopóki go nie zaznaczysz. Pliki towarzyszące nie mają osobnych wierszy: należą do skilla, a usunięcie skilla usuwa też je. Ponowny import tego samego folderu odświeża kopię i zachowuje ustawienia.

Wiersz skilla pokazuje polecenie `/nazwa`, opis i liczbę plików towarzyszących.

## Wspólna biblioteka Quaestora

AI Proxy, OpenAI, OpenRouter, Claude Code i Codex korzystają z jednego serwisu snapshotów. W zwykłym czacie i pracy narzędziowej otrzymują indeks; potrzebną treść doczytują przez cztery operacje: `search_library`, `load_skill`, `read_skill_file`, `read_reference`. HTTP korzysta z diagnostyki lub natywnych funkcji dostawcy, CLI z mostu MCP aktywnego zadania. Odczyt nie nadaje uprawnień do terminala. Natywne skille CLI pozostają osobnym mechanizmem.

**Przypnij do indeksu** daje pierwszeństwo, także bez trafienia tematu. Nie wczytuje treści i nie omija wyłączenia, zakresu folderu, flag ani budżetu. Dawne ustawienie `always` zachowuje wartość. Okno **Materiały** rozróżnia indeks, dostarczoną stronę i pominięcie przez budżet.

## Długie materiały i rewizje

Każdy odczyt zawiera SHA-256 rewizji snapshotu wraz z metadanymi i dostępnymi plikami pomocniczymi. Pierwsza strona skilla zawiera listę plików. Kolejne strony odczytuje się przez `read_skill_file(name,path,offset,revision)`, gdzie `offset` to poprzedni `next_offset`. Offset liczy znaki Unicode, a wielkość strony uwzględnia bajty UTF-8 i narzut JSON. Limit strony zależy od limitu tokenów biblioteki; maksymalny wynik skilla ma około 26 000 bajtów, treść referencji do 4000 bajtów. `outcome=truncated` oznacza fragment, nie pełny dokument. Zmieniona rewizja daje `revision_changed`. Import nadal przyjmuje pliki do 512 KB.

Zwykły czat i pojedyncza odpowiedź uczestnika debaty mają najwyżej osiem odczytów, wspólny budżet czasu i kosztu. Most CLI ogranicza odczyty do ośmiu na turę zadania. Dla modelu bez obsługi funkcji aplikacja jawnie oznacza tryb zgodności tekstowej. Nie jest to gwarancja obsługi narzędzi po stronie dostawcy.

## Jawny wybór

`/przeglad-kodu src/main.rs` rozwiązuje skill w bibliotece Quaestora przed wywołaniem dowolnego wykonawcy. `$ARGUMENTS` jest zastępowane argumentami; bez znacznika argumenty są dopisane na końcu. Wiadomość użytkownika pozostaje zachowana. Nieznana nazwa pozostaje zwykłym tekstem; znany, ale wyłączony lub niedostępny w folderze skill zwraca błąd.

**Wczytaj do tej tury** wstawia do szkicu `/library <id>` i zachowuje wpisane zadanie. Materiał jest odczytywany przy wysłaniu wiadomości, w zakresie wybranej rozmowy. Odczyt jest ograniczony budżetem i raportowany. Skill z `disable-model-invocation` można wybrać jawnie; zgoda na jego dalszy odczyt wygasa wraz z następną wiadomością użytkownika. `user-invocable: false` blokuje jawne wywołanie.

## Edycja i reimport

**Edytuj materiał** otwiera lokalną treść (w tym frontmatter skilla), opis zastosowania, tagi, URL źródła, wersję produktu, datę przeglądu i zakres folderu. Pusty zakres oznacza materiał globalny. Edytor zapisuje tylko snapshot, nie źródłowy plik. Kontrola rewizji chroni przed zapisaniem nieaktualnego edytora. Dobry skill określa zastosowanie i wykluczenia, wymagane dane, kroki, wynik, weryfikację i warunki przerwania.

Ponowny import zachowuje id, aktywność, przypięcie i zakres. Gdy treść została lokalnie poprawiona, konflikt pokazuje obecną i importowaną wersję. Można zachować obecną albo zapisać wyedytowany wynik porównania. Nic nie jest wykonywane podczas importu lub edycji.

Szczegóły: [Biblioteka i kontekst](biblioteka-kontekst.md).

## Bezpieczeństwo

Treść skilla jest metodyką, a nie uprawnieniem: nie zatwierdza poleceń i nie zmienia zasad aplikacji. Import odrzuca pliki z sekretami (`.env`, klucze, `.ssh`…) i dowiązania, a treść jest maskowana tak samo jak inne materiały.
