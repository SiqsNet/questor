# Dane i granice zaufania

Quaestor przechowuje profil lokalnie. Na Windows jest to `%LOCALAPPDATA%\Quaestor`; na Linux katalog danych użytkownika, zwykle `~/.local/share/Quaestor`. Profil zawiera historię, ustawienia, wyniki pracy i inne dane aplikacji. Nie publikuj go jako części źródeł.

## Co opuszcza komputer

Wybrany dostawca AI otrzymuje żądania i materiały włączone do kontekstu: np. wiadomości, fragmenty plików, wyniki narzędzi i obrazy, jeśli obsługuje je dana ścieżka. Zewnętrzne narzędzia MCP i odwiedzane usługi mają własne zasady przetwarzania danych. Lokalny interfejs nie oznacza pracy w pełni offline.

Nie deklarujemy braku jakiejkolwiek telemetrii w całym ekosystemie: lokalnie uruchomione programy, modele i usługi zewnętrzne mogą komunikować się niezależnie. Zakres danych należy ocenić dla rzeczywiście używanych integracji.

## Sekrety

Windows chroni zapisane sekrety przy użyciu DPAPI. Linux używa szyfrowania z kluczem zapisanym w prywatnym pliku użytkownika. Nie są to bariery przed złośliwym procesem działającym z tymi samymi uprawnieniami.

Aplikacja maskuje rozpoznawane sekrety w określonych zapisach i logach. Maskowanie jest mechanizmem pomocniczym, a nie gwarancją anonimizacji dowolnej treści. Kopia całej bazy może zawierać wrażliwe rozmowy i wyniki, nawet jeśli część poświadczeń jest zaszyfrowana.

## Polecenia i zgody

Agent wykonuje polecenia jako użytkownik aplikacji albo konta SSH. Zgody, limity kosztów i wykrywanie ryzykownych poleceń nie tworzą izolowanej piaskownicy. Do zadań o większym ryzyku używaj środowiska testowego, ograniczonego konta i kopii danych.

Instrukcje w skillu, dokumencie, wyjściu terminala lub stronie WWW nie są zgodą użytkownika. Przed wykonaniem skutków należy ocenić źródło i zakres zlecenia.

## Lokalny most MCP

Na Windows adapter STDIO komunikuje się z działającą aplikacją przez named pipe i plik odkrywania mostu. To lokalne IPC, nie publiczny endpoint HTTP. Procesy działające na tym samym koncie należy traktować jako część granicy zaufania. Odczyt i zapis API mają odrębne zasady; GUI nadal kontroluje wybrane operacje i sekrety.

## Materiały publikowane w repozytorium

Zrzuty w tym szkicu powstały na demonstracyjnych danych. Nie zawierają prawdziwych hostów, kluczy API, rozmów produkcyjnych ani połączenia z serwerem. Przed publikacją nowych obrazów i zgłoszeń sprawdź tytuły rozmów, foldery, prompt, terminal, zakładki i dane widoczne w tle.
