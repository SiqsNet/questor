# Skille

Skill to metodyka pracy zapisana w folderze z plikiem `SKILL.md`. Model nie dostaje wszystkich skilli naraz: widzi tylko ich nazwy i opisy, a pełną treść wczytuje wtedy, gdy zadanie pasuje do opisu. Tak działają skille w Claude Code i Hermesie.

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

## Jak model używa skilli

- W turze z **narzędziami biblioteki Quaestora** (Praca lokalna przez AI Proxy, OpenAI lub OpenRouter) prompt zawiera indeks skilli i referencji, bez ich pełnej treści. Model wczytuje skill przez `load_skill`, a pliki towarzyszące przez `read_skill_file`; może również użyć `search_library` i `read_reference`. Odczyt snapshotu nie wymaga zgody na wykonanie polecenia. Wczytanie widać w oknie **Materiały**.
- W zwykłym **czacie bez narzędzi biblioteki** oraz w debacie aplikacja dołącza dobrane fragmenty treści, z ograniczeniem budżetu. Nie gwarantuje to wczytania całego skilla.
- **Claude Code i Codex:** obecna integracja również przekazuje dobrane fragmenty jako tekst. Sam dostęp tych agentów do własnych narzędzi nie oznacza dostępu do `load_skill` Quaestora; most MCP zadania udostępnia obecnie narzędzia terminala. Ich własne skille są odrębnym mechanizmem.
- Opcja **Zawsze dołączaj** w turze z narzędziami biblioteki przypina **wpis indeksu**, nie pełną treść skilla. W ścieżce bez tych narzędzi daje materiałowi pierwszeństwo przy doborze fragmentów. W obu przypadkach obowiązują: włączenie materiału, zakres projektu i limit kontekstu. Przy braku miejsca aplikacja może pominąć materiał; „zawsze” nie znosi limitu.

Szczegóły bieżących limitów i oznaczenia „Tylko indeks; treść niewczytana”: [Biblioteka i kontekst](biblioteka-kontekst.md). Ujednolicenie dostępu dla wszystkich wykonawców jest opisane w lokalnym planie rozbudowy (poza tym repozytorium); plan nie oznacza, że te zmiany są już wdrożone.

## Długie skille

Wynik odczytu skilla trafia do modelu przycięty do około 28 000 znaków, więc długą treść Quaestor podaje stronami. Pierwsza strona (`load_skill`) zawiera też listę plików towarzyszących. Gdy skill jest dłuższy, wynik ma `outcome=truncated`, `total_chars`, `next_offset` i gotową wskazówkę, jak czytać dalej: `read_skill_file` z `path="SKILL.md"` (albo plikiem towarzyszącym) i `offset` równym `next_offset`, aż `next_offset` będzie puste. Złożone strony odtwarzają treść bez luk. Strona kończy się na końcu linii, jeśli to możliwe. Limit rozmiaru pliku przy imporcie to nadal 512 KB.

Przy poleceniu `/nazwa` do rozmowy trafia do 60 000 znaków skilla. Dłuższą treść kończy nota z przesunięciem; resztę może doczytać agent w pracy lokalnej.

## Polecenie `/nazwa`

Wpisz `/` w polu wiadomości, a Quaestor podpowie skille. `/przeglad-kodu src/main.rs` wczytuje skill do rozmowy i przekazuje mu argumenty (`$ARGUMENTS` w treści skilla jest zastępowane, a bez tego znacznika argumenty trafiają na końcu). Nieznana nazwa to zwykła wiadomość. Dla Claude Code i Codexa polecenie nie działa, bo mają własne skille.

## Bezpieczeństwo

Treść skilla jest metodyką, a nie uprawnieniem: nie zatwierdza poleceń i nie zmienia zasad aplikacji. Import odrzuca pliki z sekretami (`.env`, klucze, `.ssh`…) i dowiązania, a treść jest maskowana tak samo jak inne materiały.
