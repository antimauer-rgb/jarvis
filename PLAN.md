# JARVIS — wstępny plan

Repo: https://github.com/antimauer-rgb/jarvis · Build: GitHub Actions (Windows) · Stack: Tauri 2 + Rust + frontend (Vite + TS + Three.js)

## Styl
Goth × Y2K × iOS × Stark. Paleta z referencji: czerń, hot pink `#ff2bd6`, biel.
Tło: `assets/bg.jpg` lekko zblurowane (~7px) + ciemna winieta. Szkło (backdrop-blur), zaokrąglone krawędzie, poświata neonowa.
Czcionki: logo blackletter (UnifrakturCook), UI: Inter/SF-like; wszystko bundlowane lokalnie.
Model 3D: wirujące wstęgi/pierścienie w stylu `assets/ref-swirl.png` (Three.js, cząsteczki + linie), reaguje na głos (słucha/mówi/myśli), obrót 360° myszą.

## Poprawka layoutu (od usera, do zastosowania w layoucie 1/A)
Pasek narzędzi: same ikonki, bez panelu/tła za ikonkami; zamiast tego wyraźniejszy border (obramowanie okna/aplikacji), a ikonki przeniesione na górę aplikacji (poziomo przy pasku tytułu). Do potwierdzenia, czy chodzi o A, czy o wybrane B.

## Okno (Tauri)
- bezramkowe, przezroczyste, własny pasek tytułu, zaokrąglone rogi (Win11 + `decorations:false`, `transparent:true`)
- zamknięcie → chowa do tray (menu: Pokaż / Wycisz mikrofon / Wyjdź)
- przycisk maksymalizacji → tryb pełnoekranowy przykrywający pasek zadań
- animacje przejść okna i widoków (fade/scale/blur), `user-select:none` wszędzie poza czatem

## Funkcje
1. **Mózg** — API Claude (klucz API w ustawieniach, przechowywany w Windows Credential Manager). Streaming odpowiedzi, system prompt z osobowością i pamięcią.
2. **Głos** — STT: Whisper lokalnie (whisper.cpp) lub Web Speech; TTS: Windows SAPI / Piper (lokalnie, offline). Przycisk wyciszenia mikrofonu + wskaźnik.
3. **Czat** — tekst obok głosu, historia.
4. **Pamięć** — SQLite: fakty o userze, projekty, preferencje; Jarvis sam zapisuje przez narzędzie `remember()` i przywołuje przez `recall()`.
5. **Samorozwój** — notatki wiedzy (`learn()`), okresowa konsolidacja pamięci, wyszukiwanie w sieci za zgodą; widok „co się nauczył”.
6. **Naturalność** — do omówienia (przerywanie mówienia, ton, krótkie odpowiedzi, imię, osobowość).

## Etapy
0. Szkielet Tauri + CI (Actions buduje .exe/.msi jako artefakt)
1. Okno custom, tło, tray, maximize, animacje
2. Czat + Claude API (streaming)
3. Model 3D
4. STT/TTS + mute
5. Pamięć (SQLite)
6. Samorozwój
7. Polerka i „naturalność”

## Odpowiedź: czy Claude z mojego planu może być mózgiem?
Subskrypcja Claude (plan czatowy) **nie daje dostępu do API** — to osobne rozliczenie. Opcje:
- **API key** z console.anthropic.com (płatność za tokeny) — najczystsze i najstabilniejsze, rekomendowane.
- Uruchamianie zainstalowanego `claude` CLI jako podproces na Twoim loginie — działa bez klucza, ale wolniejsze, a zgodność z regulaminem dla takiego użycia trzeba sprawdzić osobno.
Aplikacja zaprojektuje warstwę „mózgu” jako wymienną, więc można zmienić później.

## Do wyboru
- Layout: A „Core” / B „HUD” / C „iOS Tabs” (`mockups/3-layouts.png`)
- Mózg: API key czy CLI
- Lokalny STT/TTS (offline, większa paczka) czy systemowy (lżejszy)
