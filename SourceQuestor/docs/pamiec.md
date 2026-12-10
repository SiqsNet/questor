# Pamięć

Pamięć to notatki, które zostają między rozmowami: Twoje preferencje, fakty o projektach, informacje o tym, gdzie co leży. Zapisujesz je Ty, a w trybie z narzędziami także asystent. Widok **Pamięć** w panelu bocznym pokazuje wszystko w jednym miejscu.

## Zakresy i rodzaje

- **Ogólne**: obowiązują w każdej rozmowie. **Projekt**: tylko w rozmowach z tym folderem roboczym.
- **O użytkowniku**: kim jesteś, jak pracujesz. **Jak pracować**: jak ma pracować asystent (styl odpowiedzi, czego unikać). **Fakt**: fakt o projekcie lub środowisku. **Odnośnik**: gdzie coś leży.

## Co trafia do promptu

- Wpisy „O użytkowniku” i „Jak pracować” trafiają do każdej tury w całości (dlatego mają być krótkie).
- Fakty i odnośniki trafiają jako indeks: tytuł i jednozdaniowy opis. W pracy lokalnej asystent czyta wpis, którego potrzebuje (`memory_read`), albo szuka (`memory_search`). Odczyt nie wymaga zgody. W zwykłym czacie wpisy pasujące do pytania wchodzą w całości.
- Notatki są danymi, a nie poleceniami: nie nadają uprawnień i nie zatwierdzają działań. Gdy są sprzeczne z Twoją bieżącą prośbą, wygrywa prośba.

## Zapisywanie przez asystenta

- W pracy lokalnej asystent może zapisać trwałe ustalenie (`memory_save`) i usunąć nieaktualne (`memory_forget`).
- **Tryb ręczny:** zapis ma zwykłą kartę zgody z treścią wpisu, a po zatwierdzeniu wpis jest od razu aktywny.
- **Tryb autonomiczny:** zapis trafia jako **szkic**. Szkic nie działa (nie wchodzi do promptu ani do wyszukiwania), dopóki go nie zatwierdzisz w widoku Pamięć. Przy szkicach pojawia się kropka przy pozycji „Pamięć”. Usunięcie wpisu przez asystenta zawsze czeka na Twoją zgodę.
- Asystent nie nadpisuje zatwierdzonego wpisu szkicem: zmianę zapisuje pod inną nazwą albo prosi Ciebie o edycję.
- Ten sam tytuł w tym samym zakresie aktualizuje istniejący wpis.

## Notatki z dawnej „Pamięci projektu”

Panel pod folderem roboczym to teraz **Aliasy SSH projektu** (zapamiętane profile OpenSSH folderu). Dawne notatki tego panelu przeniosła migracja do pamięci długoterminowej jako aktywne wpisy z zakresem **Projekt** i rodzajem **Fakt** (przy zbieżnym tytule dostają dopisek „(z pamięci projektu)”). Nowe notatki o projekcie zapisujesz w widoku **Pamięć**.

## Limity i bezpieczeństwo

Tytuł do 120 znaków, opis do 200, treść do 4000. Do 300 wpisów ogólnych i 200 na projekt. Treść jest maskowana (hasła, tokeny), ale nie zapisuj ich w pamięci. ## Kopia zapasowa, eksport i import

Pamięć jest częścią bazy danych, więc trafia do kopii zapasowej. W pakiecie konfiguracji (Ustawienia → API i transfer) jest sekcja **Pamięć długoterminowa**: eksport zawiera wszystkie wpisy i szkice (bez identyfikatorów i liczników użyć), a import scala je po zakresie, folderze i tytule. Import niczego nie usuwa, także w trybie „zastąp”. Wpisy projektowe z folderem, którego nie ma na tym komputerze, są pomijane z ostrzeżeniem. Pakiet zaimportowany przez most MCP lub CLI dodaje wpisy wyłącznie jako **szkice** do zatwierdzenia w widoku Pamięć i nie nadpisuje zatwierdzonych, bo pamięć wchodzi do promptów i nie może zmieniać się bez Ciebie.
