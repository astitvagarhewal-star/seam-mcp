# seam-mcp — 14s Launch Video Script

**Format:** 1920×1080, 30fps, 14.0s (420 frames)  
**Tone:** deadpan, fast, proof-first; real terminal output, no mockups.  
**Music:** 120 BPM minimal synth — hard cuts on downbeats, silence on the fix.

## Voiceover

> **[0.0–2.0s]** "Your schema changed. Your API didn't."  
> **[2.0–6.5s]** "seam-mcp catches the drift across SQL, Rust, TypeScript, and env vars — with exact file and line."  
> **[6.5–10.5s]** "Edit a route wrong? The PostToolUse hook flags it instantly. Fix it — silence."  
> **[10.5–14.0s]** "One binary. Any coding agent. `seam-mcp` — before code ships."

## On-screen copy

| Time | On-screen text | Visual |
| :--- | :--- | :--- |
| 0.0–2.0s | `seam-mcp` / `Catch breaking drift before code ships.` | Dark terminal, blinking cursor |
| 2.0–4.0s | `4 sealed bugs. 1 command.` | `seam-mcp verify --root examples/broken-fullstack` types out |
| 4.0–6.5s | `FIELD_REMOVED · MISSING_ENDPOINT · MISSING_ENV_KEY · SCHEMA_COLUMN_DRIFT` | Real mismatch list with `producer:` / `consumer:` file:line |
| 6.5–8.5s | `PostToolUse hook: breaking edit detected` | Red warning card: `⚠ seam-mcp: 3 cross-boundary contract(s) broken by this edit` |
| 8.5–10.5s | `Fix the field. Hook goes silent.` | Warning clears, green check, empty hook output |
| 10.5–12.5s | `verify_seams · trace_seam · find_dead_contracts · seam_map` + `stdio · offline · zero cloud` | Four tool chips + four boundary labels |
| 12.5–14.0s | `cargo install seam-mcp` / `github.com/astitvagarhewal-star/seam-mcp` | Terminal cursor + end card |

## Production notes

- Use the real `examples/broken-fullstack` fixture output (captured in
  `captures/demo.txt` via `scripts/demo.sh`).
- Highlight the schema/API seam: the backend query selecting `users.name` from
  `backend/src/db.rs` vs `migrations/002_drop_name.sql` dropping it.
- Keep the hook warning on screen for at least 1.5s so the file:line pointers
  are readable; cut to silence on the fix for the "it just knows" beat.
