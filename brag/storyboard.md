# Storyboard — 14.0s @ 30fps (420 frames)

| Scene | Time | Frames | Beat / Audio | Visual | Copy |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 1. Cold open | 0.0–2.0s | 0–59 (60f) | Single synth pulse, cursor blink | Full-frame dark terminal `#0d1117`, blue cursor, faint grid | `seam-mcp`<br>`Catch breaking drift before code ships.` |
| 2. The verify | 2.0–4.0s | 60–119 (60f) | Kick + typing ticks | Terminal types `seam-mcp verify --root examples/broken-fullstack`; output begins scrolling | `4 sealed bugs. 1 command.` |
| 3. The proof | 4.0–6.5s | 120–194 (75f) | Bass enters; red flash on each error | Four error rows land in sequence: `FIELD_REMOVED` (`totalAmount`), `MISSING_ENDPOINT` (`DELETE /api/orders/*`), `MISSING_ENV_KEY` (`API_KEY`), `SCHEMA_COLUMN_DRIFT` (`users.name` -> `migrations/002_drop_name.sql`) | `Exact file:line on both sides.` |
| 4. Hook fires | 6.5–8.5s | 195–254 (60f) | Hard hit on warning | Terminal runs hook on edited `frontend/src/api.ts`; red warning card appears with `3 cross-boundary contract(s) broken` and `producer`/`consumer` lines | `PostToolUse hook: breaking edit detected` |
| 5. Silence | 8.5–10.5s | 255–314 (60f) | Music drops to silence on fix; soft chime | Warning clears; API call fixed; hook output `'' (empty = clean)` in green; route/field rows turn green | `Fix the field. Hook goes silent.` |
| 6. Toolset | 10.5–12.5s | 315–374 (60f) | Staccato arpeggio, one note per chip | Four chips pop in: `verify_seams`, `trace_seam`, `find_dead_contracts`, `seam_map`; diagonal seam line links `api_frontend`, `schema_sql`, `env_config` | `stdio · offline · zero cloud` |
| 7. CTA | 12.5–14.0s | 375–419 (45f) | Final chord, long decay | Terminal prompt types install command; URL and seam-mcp mark; cursor blinks once | `cargo install seam-mcp`<br>`github.com/astitvagarhewal-star/seam-mcp` |

## Colour & type

- Background: `#0d1117` · Text: `#e6edf3` · Accent: `#58a6ff`
- Error: `#f85149` · Success: `#3fb950` · Muted: `#8b949e`
- Font: `JetBrains Mono`, fallback `ui-monospace, SFMono-Regular, Menlo, monospace`
- Motion: 6–8 frame ease-out slides; hard cuts on 120 BPM downbeats (every 15 frames at 30fps; cuts at 60, 120, 195, 255, 315, 375).

## Caption / safe area

- Keep all terminal text inside a 1400×820px rounded panel with 24px inset and
  bottom 140px reserved for captions.
- Minimum on-screen duration for file:line rows: 1.2s.

## Render paths

- **Remotion (no assets):** `cd brag/remotion && npm install && npx remotion render SeamLaunch out/seam-launch.mp4`
- **FFmpeg (with capture):** record terminal via `brag/capture-terminal.md`, then run `bash brag/ffmpeg/compose.sh` (code ready; not executed here).
