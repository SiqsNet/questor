# Zmiany — 11.12.2026

Windows 0.5.1, schemat danych 26. Numer wersji pozostaje bez zmiany.

- Naprawiono strict JSON Schema narzędzi OpenAI: generator nie dopisuje już niedozwolonego anyOf:null. Normalizacja obejmuje również obiekty w tablicach i powrót opcjonalnych pól null do oryginalnego kontraktu.
- Komunikaty błędów OpenAI i OpenRouter zachowują message, type, code, param oraz identyfikator żądania. Szczegóły są dostępne w rozmowie, pod ikoną informacji i w logach. Body błędu jest ograniczone, a klucze i sekrety maskowane.
- Skrypt budowania pozwala ponowić samo pakowanie gotowych artefaktów przez -PackageOnly.
- Dodano [12 motywów kolorystycznych](../theme/README.md), każdy z paletą dark i light. Motywy są też w ZIP Windows.

Przed publikacją: testy lokalne Rust i frontend, kontrola schematów narzędzi, motywów, gotowego EXE oraz ZIP. Nie wykonano płatnych zapytań do modeli ani działań na serwerach SSH. Paczka Linux nadal pochodzi z wcześniejszej kompilacji z 16.11.2026 — szczegóły w [instrukcji pobierania](../release/README.md).
