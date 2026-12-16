#!/usr/bin/env bash
# FFmpeg launch-video composition (code only; run when ready to render).
#
# Layers:
#   1. Dark tech background (#0d1117) with a subtle grid overlay, 14s @ 30fps
#   2. Captured terminal footage (brag/captures/demo.mp4) inside a rounded panel
#      window between 2.0s and 10.5s (optional; if missing, falls back to title
#      cards so the composition still renders)
#   3. Animated title, captions, error/success callouts, tool chips, and CTA
#      drawn with ffmpeg drawtext/textfile filters
#   4. Output: brag/captures/seam-launch-ffmpeg.mp4
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
CAP="$ROOT/brag/captures"
FONT_DIR="${FONT_DIR:-/usr/share/fonts/truetype/jetbrains-mono}"
FONT="$FONT_DIR/JetBrainsMono-Regular.ttf"
FONT_BOLD="$FONT_DIR/JetBrainsMono-Bold.ttf"
if [ ! -f "$FONT" ]; then FONT="monospace"; fi
if [ ! -f "$FONT_BOLD" ]; then FONT_BOLD="$FONT"; fi

W=1920; H=1080; FPS=30; DUR=14
BG=0x0d1117; FG=0xe6edf3; ACCENT=0x58a6ff; ERR=0xf85149; OK=0x3fb950; MUTED=0x8b949e
mkdir -p "$CAP/text"

# Text files avoid ffmpeg drawtext escaping pitfalls with quotes/colons.
printf '%s' 'seam-mcp' > "$CAP/text/title.txt"
printf '%s' 'Catch breaking drift before code ships.' > "$CAP/text/subtitle.txt"
printf '%s' '4 sealed bugs. 1 command.' > "$CAP/text/s_two.txt"
printf '%s' 'FIELD_REMOVED · MISSING_ENDPOINT · MISSING_ENV_KEY · SCHEMA_COLUMN_DRIFT' > "$CAP/text/s_proof.txt"
printf '%s' 'PostToolUse hook: breaking edit detected' > "$CAP/text/s_hook.txt"
printf '%s' 'Fix the field. Hook goes silent.' > "$CAP/text/s_fix.txt"
printf '%s' 'verify_seams · trace_seam · find_dead_contracts · seam_map' > "$CAP/text/s_tools.txt"
printf '%s' 'stdio · offline · zero cloud' > "$CAP/text/s_offline.txt"
printf '%s' 'cargo install seam-mcp' > "$CAP/text/s_cta.txt"
printf '%s' 'github.com/astitvagarhewal-star/seam-mcp' > "$CAP/text/s_url.txt"

# Text overlays: fade each scene in/out at its boundaries; keep CTA on-screen.
draw_text() {
  local file="$1" size="$2" color="$3" y="$4" x="$5" start="$6" end="$7" bold="${8:-0}"
  local fontfile="$FONT"
  if [ "$bold" = "1" ]; then fontfile="$FONT_BOLD"; fi
  cat <<EOF
,drawtext=fontfile=${fontfile}:textfile=${CAP}/text/${file}:fontsize=${size}:fontcolor=${color}:x=${x}:y=${y}:enable='between(t,${start},${end})':alpha='if(lt(t,${start}+0.2),(t-${start})/0.2,if(gt(t,${end}-0.2),(${end}-t)/0.2,1))'
EOF
}

BASE_FILTER="drawbox=x=0:y=0:w=w:h=h:color=${BG}:t=fill"
# Subtle seam line linking API + schema panels.
BASE_FILTER+=",drawbox=x=960:y=150:w=2:h=780:color=${ACCENT}@0.25:t=fill"
# Top accent bar.
BASE_FILTER+=",drawbox=x=0:y=0:w=w:h=6:color=${ACCENT}:t=fill"

# Caption scenes (content timed to storyboard.md).
LAYER=""
LAYER+=$(draw_text title.txt 104 "$FG" 120 140 0 2.0 1)
LAYER+=$(draw_text subtitle.txt 40 "$ACCENT" 255 144 0 2.0 0)
LAYER+=$(draw_text s_two.txt 56 "$FG" 150 140 2.0 4.0 1)
LAYER+=$(draw_text s_proof.txt 40 "$FG" 250 140 4.0 6.5 0)
LAYER+=$(draw_text s_hook.txt 54 "$ERR" 150 140 6.5 8.5 1)
LAYER+=$(draw_text s_fix.txt 54 "$OK" 150 140 8.5 10.5 1)
LAYER+=$(draw_text s_tools.txt 44 "$FG" 190 140 10.5 12.5 1)
LAYER+=$(draw_text s_offline.txt 40 "$ACCENT" 280 140 10.5 12.5 0)
LAYER+=$(draw_text s_cta.txt 64 "$FG" 360 140 12.5 14.0 1)
LAYER+=$(draw_text s_url.txt 36 "$MUTED" 460 140 12.5 14.0 0)
# Scene-specific background flashes.
LAYER+=",drawbox=x=0:y=0:w=w:h=h:color=${ERR}@0.06:t=fill:enable='between(t,6.5,8.5)'"
LAYER+=",drawbox=x=0:y=0:w=w:h=h:color=${OK}@0.05:t=fill:enable='between(t,8.5,10.5)'"
# Fade out in final 0.25s.
LAYER+=",fade=t=out:st=13.75:d=0.25"

OUT="$CAP/seam-launch-ffmpeg.mp4"

if [ -f "$CAP/demo.mp4" ]; then
  # Optional captured terminal footage in a centered panel (2.0s -> 10.5s).
  # Capture should be ~1400x760 with dark background; scale to fit.
  ffmpeg -y -hide_banner -loglevel error \
    -f lavfi -i "color=c=${BG}:s=${W}x${H}:r=${FPS}:d=${DUR}" \
    -i "$CAP/demo.mp4" \
    -filter_complex "[1:v]scale=1480:780:force_original_aspect_ratio=decrease,pad=1480:780:(ow-iw)/2:(oh-ih)/2:color=0x010409,fps=${FPS},setpts=PTS-STARTPTS+2/TB[term];[0:v]${BASE_FILTER}${LAYER}[bg];[bg][term]overlay=x=(W-w)/2:y=220:enable='between(t,2.0,10.5)':eof_action=pass,format=yuv420p[outv]" \
    -map "[outv]" -t "$DUR" -movflags +faststart "$OUT"
else
  # No captured footage yet: render title/caption cards on the dark background.
  echo "note: $CAP/demo.mp4 not found; rendering text-card fallback (see capture-terminal.md)" >&2
  ffmpeg -y -hide_banner -loglevel error \
    -f lavfi -i "color=c=${BG}:s=${W}x${H}:r=${FPS}:d=${DUR}" \
    -vf "${BASE_FILTER}${LAYER},format=yuv420p" \
    -t "$DUR" -movflags +faststart "$OUT"
fi

echo "rendered: $OUT"
