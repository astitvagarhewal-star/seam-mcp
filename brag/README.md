# seam-mcp launch video (14s)

This directory contains the script, storyboard, terminal capture instructions,
and Remotion/FFmpeg composition code for a **14-second** launch video.

> **Resource note:** these are source files only. No headless browser or MP4
> rendering was run while creating them — render locally or in CI when ready.

## Files

| File | Purpose |
| :--- | :--- |
| `video-script.md` | Punchy 14s voiceover + on-screen copy script |
| `storyboard.md` | Frame-accurate timing breakdown (14.0s @ 30fps = 420 frames) |
| `capture-terminal.md` | Exact commands to capture real output from `scripts/demo.sh` on `examples/broken-fullstack` |
| `capture-demo.sh` | Helper that captures `scripts/demo.sh` output to `captures/demo.txt` |
| `remotion/` | Remotion composition (`SeamLaunch`) with frame-driven terminal animation; no external assets required |
| `ffmpeg/` | FFmpeg composition script for overlaying captions on a captured terminal recording |

## Message

**Catch breaking schema/API drift before code ships.**

The video shows real `seam-mcp` output on the seeded `examples/broken-fullstack`
fixture: a dropped SQL column (`users.name`) still selected by the backend, a
frontend field (`totalAmount`) missing from the backend DTO, a missing `DELETE`
route, and an undefined `API_KEY` env var — followed by the PostToolUse hook
warning on a breaking edit and going silent once the frontend is fixed.

## Quick capture (no rendering)

```bash
cargo build --release --workspace
bash brag/capture-demo.sh
# -> brag/captures/demo.txt
```

For a visual terminal recording to feed the FFmpeg composition, see
`capture-terminal.md`. For the Remotion composition, see `remotion/README.md`.
