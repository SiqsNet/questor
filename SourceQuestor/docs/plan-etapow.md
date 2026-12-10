# Plan etapów

Plan jest opcjonalnym sposobem wykonania przewidywalnego zadania w trybie **Praca lokalna**. Model proponuje 1–8 etapów. Każdy zawiera polecenie oraz osobne polecenie weryfikujące wynik. Aplikacja wykonuje etapy kolejno, bez pytania modelu o każdy następny krok i o zwykły postęp procesu.

1. Otwórz rozmowę w trybie **Praca lokalna**. Jeżeli pracujesz na serwerze, udostępnij tej rozmowie jego terminal SSH.
2. Otwórz **Zadania AI → Plan etapów** i zaznacz **Zezwalaj na plan etapów w tej rozmowie**. Napisz, jakie zadanie ma zostać rozpisane na etapy.
3. Przejrzyj cały plan, cel, polecenia i weryfikacje. Każde polecenie nadal podlega dotychczasowej polityce zgód. Samo włączenie planu nie zatwierdza jego działań.

Przykład prośby: „Przygotuj plan: rozpoznanie wersji, utworzenie i sprawdzenie kopii, aktualizacja, sprawdzenie wersji i stanu usług. Nie przechodź do zmiany bez potwierdzonej kopii”.

Plan pokazuje etap bieżący, stan wykonania i osobny stan weryfikacji. Dopiero kod wyjścia 0 obu poleceń pozwala przejść dalej. To, co weryfikuje polecenie, musi odpowiadać rzeczywistemu warunkowi sukcesu; samo wypisanie komunikatu „OK” nie jest sprawdzeniem usługi czy kopii. Wyjścia i ich identyfikatory `R…` są dostępne w zwykłych kartach działań.

Przy automatycznym zatwierdzaniu backend może przejść przez dozwolone etapy bez kolejnych wywołań modelu. Gdy następna karta wymaga człowieka, plan czeka na zgodę. Obowiązują limity kroków, czasu i dostępnego kosztu; każde wykonanie i każda weryfikacja zużywają osobny krok. Pojedyncze polecenie ma limit do 2 godzin, dodatkowo ograniczony pozostałym czasem zadania. Koszt można ograniczać tylko na podstawie danych raportowanych przez dostawcę.

**Zatrzymaj plan** przerywa bieżące działanie i blokuje kolejne. Wyłączenie zezwolenia blokuje kolejne etapy. Zatrzymanie nie cofa wykonanych zmian. Po przerwaniu SSH proces na serwerze może nadal pracować — sprawdź jego stan przed ponowieniem.

Błąd, nieudana weryfikacja, zmiana kierunku, zmiana polecenia/folderu lub udostępnienia zatrzymuje plan. Po restarcie aplikacji jego skutek jest oznaczony jako nieznany. Plan nie jest ponawiany ani automatycznie wznawiany. Przed nowym planem po rozpoczętej, przerwanej operacji wymagana jest nowa wiadomość użytkownika i osobny, poprawnie zakończony odczyt stanu. Zmiana planu oznacza utworzenie nowego planu i ponowną ocenę zgód.
