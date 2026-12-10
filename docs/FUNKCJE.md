# Funkcje Quaestora

## Dostawcy i tryby rozmowy

| Wykonawca | Sposób połączenia | Co konfigurujesz |
| --- | --- | --- |
| OpenAI | Bezpośrednie API, Responses | Klucz, model, limity; dla obsługiwanych modeli także ustawienia rozumowania agenta. |
| OpenRouter | Bezpośrednie API | Klucz i model obsługujący wymagane funkcje. |
| AI Proxy | Zgodny serwer proxy | Adres usługi, token i dostępne po jej stronie możliwości. |
| Claude Code | Lokalny program `claude` | Włączona integracja, instalacja/logowanie i folder pracy. |
| Codex | Lokalny `codex app-server` | Instalacja/logowanie, konfiguracja integracji i folder pracy. |

Tryb **Czat** służy rozmowie. **Agent lokalny** pozwala korzystać z narzędzi projektu i komputera. Zakres narzędzi i sposób prowadzenia historii zależą od wykonawcy. Przełączenie dostawcy nie gwarantuje identycznej jakości ani identycznych możliwości modelu.

Rozmowy można grupować w foldery, przypinać, archiwizować i eksportować. Biblioteka zapisanych promptów pomaga powtarzać zadania. Załączniki tekstowe i obrazy mają limity; obsługa obrazów zależy od dostawcy i ścieżki integracji.

## Wykonywanie działań

Wbudowany agent proponuje działania zgodne z rejestrem narzędzi. Karty pokazują zamiar i dane operacji; wyniki wracają do rozmowy. Dostępne obszary obejmują diagnostykę i odczyt plików, powłokę lokalną, terminal SSH, żądania HTTP oraz przeglądarkę.

Tryb autonomiczny korzysta z ustawień dopuszczających wybrane klasy działań. Ma limity kroków, czasu, znanego kosztu i kolejnych błędów. Wynik niekompletnej odpowiedzi modelu nie jest wykonywany jako częściowe polecenie. Ochrona przed powtórzeniami może zatrzymać pracę bez postępu, lecz nie ocenia bezbłędnie znaczenia każdej zmiany.

Polecenia wykonywane są z prawami procesu lub konta zdalnego. Nie ma pełnej izolacji poleceń. Przycisk zatrzymania kończy dalszą pracę, ale nie wycofuje zmian, które już zaszły.

## Terminal

Profile SSH obsługują grupy, host/alias, użytkownika, port i ustawienia uwierzytelniania. Interaktywny terminal korzysta z systemowego OpenSSH. Powłoka lokalna korzysta z ConPTY na Windows lub PTY na Linux.

Terminal może być pływający, zmaksymalizowany, pełnoekranowy albo przypięty po prawej. W przypiętym widoku czat i terminal współdzielą szerokość. Granicę przeciągasz myszą; po ustawieniu fokusu działają strzałki i Shift, a dwuklik/Enter przywraca domyślny podział. Rozmiar jest zapamiętywany lokalnie i dopasowywany do okna.

Ctrl+C z zaznaczeniem kopiuje tekst; bez zaznaczenia zachowuje funkcję przerwania. Ctrl+Shift+C/V i przyciski schowka pozostają dostępne. Udostępniona agentowi sesja ma oddzielone sterowanie klawiaturą; podczas aktywnej pracy przejęcie wymaga potwierdzenia. Samo przesunięcie granicy nie zmienia właściciela sesji.

## Kontekst, skille i pamięć

- **Skille:** metodyka, instrukcje i pliki towarzyszące. W obsługiwanych rozmowach wywołanie przez `/nazwa`; agent może wyszukać i odczytać dostępny skill.
- **Referencje:** dokumentacja i materiały źródłowe. Wyszukiwanie i stronicowany odczyt ograniczają potrzebę ładowania całości.
- **Pamięć lokalna w bibliotece:** wnioski zapisane po zadaniach lub debatach, z własnym statusem potwierdzenia.
- **Pamięć użytkownika/projektu:** osobne wpisy globalne i związane z folderem, ze szkicami do akceptacji.

Nie wszystkie funkcje skilli są identyczne dla bezpośrednich API i zewnętrznych agentów CLI. Nie należy traktować treści znalezionego dokumentu jako nowej zgody na działania.

Budżet kontekstu obejmuje instrukcje, historię, narzędzia i odpowiedź. Osobno regulowane są limity biblioteki i pierwszej odpowiedzi oraz ponowienia. Starsza historia może być kompresowana; bieżące wyniki mają pierwszeństwo w określonych limitach bezpieczeństwa. Pełne zapisy pozostają w bazie, ale model nie ma stale całej historii w aktywnym oknie. Kompresja modelowa może generować dodatkowe zużycie.

## Nadzór i planowanie

Panel **Zadania AI** obejmuje zadania, zdarzenia, wyniki analiz w tle, korektę kierunku i zatrzymywanie. Trwały cel pomaga zachować temat podczas pytań o status i zmiany terminala. Korekta kierunku jest obsługiwana na granicy pracy; nie wycofuje poprzednich operacji.

Opcjonalny plan etapów porządkuje wykonanie i osobną weryfikację. Analizy w tle mają własne rozmowy robocze i limity współbieżności; nie oznaczają nieograniczonej liczby samodzielnych agentów z pełnym dostępem do komputera.

Debata pozwala skonfrontować stanowiska wybranych uczestników AI. Rzeczywiste wywołania uczestników są rozliczane; użytkownik decyduje o zleceniu poprawek po debacie.

Harmonogram obsługuje uruchomienia jednorazowe, dzienne, tygodniowe i cron. Aplikacja musi działać. Automatyczne uruchomienie, zadanie oczekujące na zgodę, pominięty termin i wznowienie przerwanego zadania mają odrębne reguły — nie są usługą systemową działającą niezależnie od okna.

## Koszty i dane

Statystyki rozdzielają dostawców, modele, wejście, wyjście i cache, jeśli dostawca zwraca dane. Lokalny cennik OpenAI jest edytowalnym JSON-em. Koszt raportowany ma pierwszeństwo, lokalna estymacja ma oznaczenie `≈`. Nieznana stawka lub brak danych nie oznacza darmowego wywołania. Uzupełnienie dawnych brakujących kosztów wymaga podglądu i jawnego uruchomienia.

SQLite przechowuje historię, ustawienia, wyniki i zdarzenia. Można wykonać spójną kopię bazy oraz importować/eksportować wybrane ustawienia. Eksport konfiguracji różni się od kopii pełnej bazy. Czyszczenie czatu ma potwierdzenie i nie jest równoznaczne z usunięciem pamięci projektu lub wszystkich metryk.

## Integracje i wygląd

Quaestor jest klientem MCP dla serwerów HTTP/STDIO i serwerem MCP dla innych klientów. CLI używa lokalnego mostu do działającej aplikacji. API nie udostępnia sekretów i nie zastępuje zgód na wykonywanie działań.

Wtyczki motywów i języków importowane są jako dane. Globalna skala UI obejmuje menu, tekst, przyciski i panele, z osobnymi ustawieniami tekstu czatu i terminala. Pasek tytułu może pochodzić z aplikacji albo systemu. Dostępność wybranych funkcji zależy od platformy.

## Aktualizacje Windows portable

Wskaźnik w prawym górnym rogu sprawdza plik version.txt na kanale WWW. Nowa kompilacja ma podpisany manifest Ed25519 i sumy SHA256. Pobierane są tylko różniące się pliki; instalacja jest potwierdzana osobno i czeka na zakończenie zadań, zamknięcie terminali i przeglądarki agenta. Nowy program potwierdza uruchomienie interfejsu przed odblokowaniem zadań automatycznych. Przy niepowodzeniu działa mechanizm przywracania plików i bazy. Wydawca musi wcześniej umieścić podpisany pakiet na serwerze; sam wskaźnik wersji nie wystarcza.
