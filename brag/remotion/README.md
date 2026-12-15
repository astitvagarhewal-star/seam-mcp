# Remotion composition (14s @ 30fps)

Source-only composition; no render was executed when this was authored.

```bash
cd brag/remotion
npm install
npm run studio      # preview
npm run render      # -> out/seam-launch.mp4 (420 frames, 1920x1080)
```

- `SeamLaunch.tsx` is self-contained (no external assets required). It animates
  the real fixture command, the four seeded error classes, the PostToolUse hook
  warning -> silence beat, the four MCP tools, and the CTA.
- To swap in captured footage, record `brag/captures/demo.mp4` (see
  `../capture-terminal.md`) and either replace the terminal mockup with
  Remotion's `<OffthreadVideo src={staticFile("demo.mp4")} />` or use the
  FFmpeg composition in `../ffmpeg/compose.sh`.
