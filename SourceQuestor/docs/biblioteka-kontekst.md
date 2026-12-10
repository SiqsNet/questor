# Biblioteka, kontekst i czyszczenie czatu

## Materiały są dostępne, a nie automatycznie wczytane

AI Proxy, OpenAI, OpenRouter, Claude Code i Codex otrzymują indeks biblioteki, bez automatycznego wklejania całych dokumentów. **Przypnij do indeksu** daje pierwszeństwo, ale zachowuje zakres folderu, włączenie, flagi i limity. **Wczytaj do tej tury** oraz `/nazwa argumenty` są jawnym żądaniem ograniczonego odczytu tego samego snapshotu dla każdego wykonawcy.

Model wyszukuje metadane przez `search_library` (10 wpisów), wczytuje skill przez `load_skill`, referencję przez `read_reference`, plik pomocniczy przez `read_skill_file`. Odczyt zwraca rewizję i `next_offset`; kolejne strony muszą należeć do tej samej wersji. Wyłączenie lub zmiana zakresu blokuje przyszłe odczyty. Danych wcześniej przekazanych modelowi nie można cofnąć.

Zwykły czat ma tylko narzędzia biblioteki, bez dodatkowych praw do terminala. W debacie uczestnicy dostają wspólny manifest biblioteki; zmiana materiałów przerywa odczyt komunikatem `revision_changed`, zamiast mieszać wersje. Claude Code i Codex korzystają z MCP zadania. Ich własne skille pozostają odrębne. Dla endpointów bez obsługi funkcji dostępny jest jawnie oznaczony tryb zgodności tekstowej. Wartość starego `always` zostaje zachowana jako przypięcie, nie pełny odczyt.

Okno **Materiały → Szczegóły dostarczenia** pokazuje indeks/fragment/pełny odczyt/pominięcie, rewizję, zakres strony, przyczynę, dostawcę, zadanie i turę oraz szacunek tokenów. Stare zapisy są oznaczone jako niepełna diagnostyka. Rejestr odczytu potwierdza dostarczenie danych; nie dowodzi, że model zastosował instrukcję lub zweryfikował wniosek w praktyce.

Krótkie „ponów operację”, „kontynuuj” i podobne polecenia dziedziczą temat wcześniejszej merytorycznej wiadomości użytkownika. Ogólne czasowniki nie służą jako samodzielne słowa kluczowe do dobierania dokumentów. Indeks preferuje materiały przypięte i materiały bieżącego projektu. W trybie narzędziowym dopasowanie nie przeszukuje pełnych dokumentów: opiera się na tytule i metadanych skilla.

## Limity

**Ustawienia → Tryb autonomiczny → Kompresja kontekstu** zawierają:

- **Limit indeksu i materiałów:** domyślnie 4096 szacowanych tokenów, zakres 0–16384. W pracy na żądanie połowa stanowi rezerwę indeksu, druga połowa obejmuje łączną treść i narzut wyników w odpowiedzi. Jawny wybór materiału wykorzystuje tę samą rezerwę odczytu.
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
