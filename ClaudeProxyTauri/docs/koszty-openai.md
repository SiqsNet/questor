# Koszty OpenAI i edytowalny cennik

W **Ustawienia → Konfiguracja AI → Cennik i koszty OpenAI** znajduje się tabela stawek i edytor JSON. Cennik zapisuje się w lokalnej bazie, w `settings` pod kluczem **`openai_pricing_v1`**. Zmiana działa dla kolejnych żądań i nie wymaga ponownej kompilacji.

1. Rozwiń **Edytuj cennik JSON**.
2. Zmień ceny lub dodaj dokładne nazwy modeli, aliasy i tryby usługi.
3. Kliknij **Zapisz cennik**. Niepoprawny JSON, ujemne stawki, nieznane pola i niejednoznaczne dopasowania są odrzucane.

[Przykładowy JSON](openai-pricing.example.json) można edytować w dowolnym edytorze i wkleić do pola. Zapis zastępuje cały cennik. **Wstaw cennik początkowy** wypełnia pole wartościami dostarczonymi z aplikacją; dopiero Zapisz zatwierdza zmianę. **Wczytaj zapisany cennik** przywraca zawartość z bazy.

## Stawki i obliczenie

Ceny są w USD za **1 milion tokenów**, według [oficjalnego cennika OpenAI](https://developers.openai.com/api/docs/pricing), zweryfikowanego 23.11.2026. Cennik początkowy zawiera GPT-6.1 Sol, GPT-6.2 Sol, GPT-6.2 Astra i GPT-6 Luna w trybach Standard (`default`, `standard`) oraz Fast (`priority`, `fast`). Dopasowanie jest dokładne; nowy model, snapshot lub tryb wymaga własnego wpisu albo jawnego aliasu. Dane nie są samoczynnie pobierane z internetu.

Pola `input_usd_per_million`, `cached_input_usd_per_million`, `cache_write_usd_per_million` i `output_usd_per_million` oznaczają odpowiednio wejście, odczyt cache, zapis cache i wyjście. Wyjście uwzględnia raportowane tokeny rozumowania; nie doliczamy ich ponownie. Obecne zapytania aplikacji używają domyślnego cache 30 min, którego stawki zapisu są w cenniku początkowym.

Gdy wszystkie kategorie są znane:

```text
zwykłe_wejście = input_tokens − cached_tokens − cache_write_tokens
USD = (zwykłe_wejście × input_rate
       + cached_tokens × cached_rate
       + cache_write_tokens × write_rate
       + output_tokens × output_rate) / 1 000 000
```

Zapis cache jest pełną stawką za tę kategorię, a nie dodatkiem do zwykłego wejścia. Progi i mnożniki długiego kontekstu stosowane są **do pojedynczego żądania**, przed zsumowaniem sesji. Wpis GPT-6.1 Sol uwzględnia próg ponad 272 000 tokenów wejścia: ×2 dla wejścia i cache, ×1,5 dla wyjścia. Dla GPT-6.2 początkowe wpisy obejmują wejście do 272 000 tokenów; większe wejście pozostaje bez wyceny do uzupełnienia odpowiedniego wpisu. Bieżący budżet roboczy aplikacji jest niższy.

`service_tiers` określa dopuszczone tryby usługi. Gdy odpowiedź nie zawiera trybu, używane jest jawne założenie `default_service_tier`. `max_input_tokens` ogranicza zakres ważności ceny; `long_context` definiuje próg i mnożniki. Stawki nie obejmują podatków, rabatów umownych, dopłat regionalnych i usług rozliczanych poza tokenami.

## Brak danych i historia

`missing_cache_policy`:

- `conservative`: przy brakującej kategorii cache wycenia nierozpoznane tokeny według wyższej z możliwych stawek i zapisuje to założenie. Kwota może zawyżać faktyczny koszt.
- `reject`: przy niepełnych wymaganych danych cache pozostawia koszt nieznany.

Brak wejścia lub wyjścia, sprzeczne liczniki, nieznany model/tryb albo wyłączony kalkulator pozostawiają brak wyceny. Nie są traktowane jako darmowe wywołanie. Prawidłowy koszt 0 pozostaje osobną, znaną wartością.

Każde żądanie zachowuje użyty wariant cennika, stawki, kategorię kosztu i założenia. Zmiana ceny w trakcie odpowiedzi nie zmienia wyceny rozpoczętego żądania. Dane tokenowe pozostają tymi, które zgłosił dostawca.

Do dawnej historii służą **Podgląd brakujących kosztów OpenAI** oraz **Uzupełnij koszty z podglądu**. Podgląd pokazuje liczbę żądań, sumę szacunkową, brakujące wyceny i liczbę założeń. Obejmuje do 5000 brakujących kosztów bezpośredniego OpenAI. Zatwierdzenie dotyczy wyłącznie identyfikatorów z tego podglądu; zmiana cennika wymaga nowego podglądu. Istniejące koszty, w tym 0 i wcześniejsze szacunki, nie są nadpisywane. Historyczna kwota jest szacunkiem według wybranego obecnego cennika, z zapisaną informacją o takim przeliczeniu. Nie zmieniamy historii automatycznie przy instalacji.

## Statystyki i budżet

W Statystykach AI i podsumowaniu rozmowy **≈** oznacza udział lokalnego szacunku. Statystyki rozdzielają kwoty z API od szacowanych i pokazują pokrycie wyceną. Rozliczenie dostawcy ma pierwszeństwo. Cennik dotyczy bezpośredniego API OpenAI; dane OpenRouter, Claude Code i Codex pozostają rozliczane przez ich dotychczasowe źródła.

Budżety autonomii i planów etapów uwzględniają również szacunki. Uzupełnienie kosztów dawnych żądań nie zużywa budżetu nowego planu. Limit korzysta z dostępnych danych; żądania bez wyceny i koszt pojedynczej rozpoczętej odpowiedzi mogą ograniczać jego dokładność. Ostateczne rozliczenie następuje u dostawcy.

## GPT-6 Luna

Model `gpt-6-luna` (bez `.0`) ma stawki Standard USD/1 mln: wejście **0.10**, odczyt cache **0.01**, zapis cache 30 min **0.125**, wyjście **0.50**. Fast ×2; powyżej 272000 tokenów wejścia obowiązują mnożniki wejścia/cache ×2 i wyjścia ×1.5 dla całego żądania. Migracja dopisuje brakujące warianty Luny, zachowuje własne wpisy i nie przelicza historii. Źródło: [oficjalna karta modelu](https://developers.openai.com/api/docs/models/gpt-6-luna).
