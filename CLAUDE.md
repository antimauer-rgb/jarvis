# Jarvis — zasady pracy

## Skille
Zainstalowane w `~/.claude/skills`: canvas-design, theme-factory, artifacts-builder, webapp-testing, mcp-builder, skill-creator, web-asset-generator (+ wbudowane frontend-design, code-review, simplify, claude-api).

Domyślnie używaj ich sam, bez proszenia, gdy pasują:
- UI, style, komponenty, animacje → `frontend-design` + `theme-factory`
- grafiki, plakaty, tło, ikony aplikacji, favicony → `canvas-design`, `web-asset-generator`
- testowanie interfejsu w przeglądarce/Tauri dev → `webapp-testing`
- wywołania Claude API w apce (mózg Jarvisa) → `claude-api`
- po większej zmianie kodu → `simplify`, potem `code-review`
Na początku odpowiedzi powiedz jednym zdaniem, którego skilla użyłeś.

## Styl UI
Goth × Y2K × iOS × Stark. Czerń, hot pink `#ff2bd6`, biel. Tło `assets/bg.jpg` zblurowane. Brak zaznaczania tekstu poza czatem. Szczegóły w `PLAN.md`.

## Pisanie (dla mnie i dla Jarvisa)
Zasady w `prompts/natural-writing.md`. Odpowiedzi po polsku, krótko, jak człowiek.
