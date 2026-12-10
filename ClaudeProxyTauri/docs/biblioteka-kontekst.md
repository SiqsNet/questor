# Biblioteka, kontekst i czyszczenie czatu

## Materiały są dostępne, a nie automatycznie wczytane

W turze z narzędziami biblioteki Quaestora (AI Proxy, OpenAI lub OpenRouter w Pracy lokalnej) model otrzymuje mały indeks pasujących skilli i referencji. Indeks zawiera nazwy, identyfikatory i krótkie opisy skilli; nie zawiera treści dokumentów. W oknie **Materiały** taki wpis jest oznaczony **Tylko indeks; treść niewczytana**. „Zawsze” przypina wpis indeksu, zamiast wstrzykiwać całą treść skilla. Włączenie materiału, zakres projektu oraz limity nadal obowiązują; przypięcie nie gwarantuje miejsca w kontekście.

Możesz napisać „Wczytaj skill review” albo wskazać nazwę referencji. Model może też sam wybrać materiał potrzebny do zadania: wyszukuje metadane przez `search_library`, wczytuje skill przez `load_skill`, referencję przez `read_reference`. Katalog jest stronicowany po 10 pozycji, referencje po 4000 znaków. Wyłączenie materiału i zakres projektu obowiązują również przy odczycie. Pliki towarzyszące skilla czytane są przez `read_skill_file`.

Nie należy ponownie wczytywać treści, która nadal jest w kontekście. Po jej kompresji można doczytać potrzebny fragment. Odczyt snapshotu biblioteki nie wykonuje poleceń ani nie zatwierdza zmian.

W zwykłym czacie bez narzędzi pozostaje ograniczony wybór pasujących fragmentów, ponieważ model nie ma tam narzędzia do ich późniejszego wczytania. Także ten wybór podlega limitowi biblioteki i pierwszeństwu bieżącej tury.

Obecna integracja Claude Code i Codex także korzysta z dołączania dobranych fragmentów jako tekstu: jej most MCP zadania nie udostępnia jeszcze narzędzi biblioteki. Tak samo fragmenty dobierane są dla debaty. W tych ścieżkach „Zawsze” daje pierwszeństwo przy wyborze materiału, ale nie oznacza wstrzyknięcia całej treści. Lokalny plan ujednolicenia (poza tym repozytorium) opisuje przyszły wspólny kontrakt; nie jest opisem wdrożonej funkcji.

Krótkie „ponów operację”, „kontynuuj” i podobne polecenia dziedziczą temat wcześniejszej merytorycznej wiadomości użytkownika. Ogólne czasowniki nie służą jako samodzielne słowa kluczowe do dobierania dokumentów. Indeks preferuje materiały przypięte i materiały bieżącego projektu. W trybie narzędziowym dopasowanie nie przeszukuje pełnych dokumentów: opiera się na tytule i metadanych skilla.

## Limity

**Ustawienia → Tryb autonomiczny → Kompresja kontekstu** zawierają:

- **Limit indeksu i materiałów:** domyślnie 4096 szacowanych tokenów, zakres 0–16384.
- **Maksymalny udział biblioteki:** domyślnie 20% wejścia po odjęciu rezerw odpowiedzi i systemu, zakres 0–50%.
- **Budżet po wczytaniu materiału:** domyślnie 49152 tokeny; 0 wyłącza zwiększenie, pozostały zakres 16384–65536. Działa tylko po zakończonym jawnym `load_skill`, `read_skill_file` lub `read_reference` w bieżącej turze. Sam indeks i wyszukiwanie nie zwiększają limitu.

Obowiązuje najniższy limit biblioteki: limit tokenów, udział procentowy lub miejsce pozostałe po zabezpieczeniu bieżącej wiadomości, oczekujących działań i najnowszego ograniczonego wyniku. Uwzględniamy nagłówki, metadane, indeks oraz dołączaną pamięć biblioteczną. Ustawienie 0 dla limitu lub udziału wyłącza automatyczne dołączanie; wyszukiwarka biblioteki nadal jest dostępna w schemacie narzędzi.

Domyślny budżet roboczy pozostaje 32768. Zwiększony limit nie podnosi ograniczenia konkretnej rozmowy. Nowa wiadomość użytkownika kończy zwiększenie z poprzedniej tury. Historia nadal jest kompresowana, pełne wyniki zachowane w bazie i dostępne przez `read_result`. Nie ma automatycznego, nieograniczonego rozszerzania kontekstu.

Kompresja oblicza próg po uwzględnieniu rzeczywistych instrukcji, schematu narzędzi, obrazów, stanu tury i przydzielonej biblioteki. Liczby są konserwatywnymi szacunkami UTF-8, nie licznikiem rozliczeniowym API.

W **Zadania AI → oś czasu → context.budget** oraz w informacjach przy błędzie widoczny jest podział budżetu. Logi: kategoria `context`, akcja `budget_plan`. Minimalny kontekst bieżącej tury jest częścią miejsca na historię, nie dodatkowym kosztem do ponownego zsumowania.

## Wyczyść czat

Obok **Pamięć projektu** znajduje się **Wyczyść czat**. Potwierdzenie trwale usuwa wiadomości i ich wyniki, załączniki zapisane przy wiadomościach, zwinięcia, rejestr zadania, plany, przebiegi debat i lokalny stan zadań tej rozmowy. Kończy udostępnienie terminala/przeglądarki i odłącza identyfikatory sesji Claude Code/Codex. Usuwa też szkic wiadomości i kolejkę w interfejsie oraz zgodę „Wykonaj zawsze” tej rozmowy.

Pozostają nazwa i konfiguracja rozmowy, pamięć projektu i pamięć trwała, biblioteka, profile SSH, globalne preferencje, techniczne logi oraz statystyki API/kosztów. Wyczyszczenie czatu nie oznacza usunięcia trwałej pamięci projektu. Funkcja nie cofa poleceń wykonanych na komputerze lub serwerze i nie usuwa historii w zewnętrznych usługach.

Podczas aktywnego zadania czyszczenie jest zablokowane. To operacja nieodwracalna; przycisk sam nie usuwa danych, dopiero potwierdzenie. Instalacja aktualizacji nie uruchamia czyszczenia.

## Pamięć lokalna w bibliotece

Obok kafelków **Skill** i **Referencje** znajduje się **Pamięć lokalna**. Kliknięcie kafelka pokazuje wyłącznie wnioski i ustalenia zapisane przez aplikację z zadań oraz debat. Obejmuje także dotychczasowe wpisy; nie trzeba ich ponownie importować. Zwykłe pliki dokumentacji pozostają w Referencjach, a metodyki w Skillach.

Każda kategoria pokazuje licznik. Podgląd, potwierdzenie skuteczności, włączanie i usuwanie działają jak dotychczas. Zaznaczanie i usuwanie zbiorcze obejmuje tylko widoczne, niewbudowane wpisy po uwzględnieniu kategorii i wyszukiwania. Przed usunięciem widoczny jest zakres i liczba wpisów. **Pokaż wszystkie kategorie** pozwala przejść do wspólnej listy. Po imporcie otwiera się kategoria importowanego materiału.

Nowy bloczek porządkuje widok wniosków zadań i debat. Osobny widok **Pamięć** w panelu bocznym nadal służy trwałym notatkom użytkownika i projektu. Włączenie wpisu lokalnego nie zatwierdza poleceń ani nie omija limitów kontekstu.
