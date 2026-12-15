import React from "react";
import {
  AbsoluteFill,
  Easing,
  Sequence,
  interpolate,
  spring,
  useCurrentFrame,
  useVideoConfig,
} from "remotion";

/**
 * seam-mcp 14s launch video — self-contained Remotion composition.
 *
 * No external video/audio assets are required; all terminal output is driven
 * by frame-local timing. Real captured output can be swapped into the
 * `VERIFY_LINES` / `HOOK_LINES` arrays from brag/captures/demo.txt.
 *
 * Storyboard timings (30fps):
 *   0-60      title + tagline
 *   60-195    verify command -> 4 seeded errors + schema/API seam proof
 *   195-255   PostToolUse hook fires on breaking edit
 *   255-315   fix -> hook goes silent
 *   315-375   four MCP tools + offline/stdio claim
 *   375-420   CTA (install + repo URL)
 */

const COLORS = {
  bg: "#0d1117",
  panel: "#010409",
  border: "#30363d",
  text: "#e6edf3",
  muted: "#8b949e",
  accent: "#58a6ff",
  error: "#f85149",
  success: "#3fb950",
  warn: "#d29922",
};

const MONO =
  '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';

const VERIFY_LINES: Array<{text: string; color?: string}> = [
  {text: "$ seam-mcp verify --root examples/broken-fullstack", color: COLORS.accent},
  {text: "seam-mcp: 8 mismatch(es)"},
  {
    text: "[FIELD_REMOVED] error `OrderResponse.totalAmount` field `totalAmount` has no matching field in backend struct `OrderResponse`",
    color: COLORS.error,
  },
  {
    text: "  producer: backend/src/models.rs:4  consumer: frontend/src/api.ts:8",
    color: COLORS.muted,
  },
  {
    text: "[MISSING_ENDPOINT] error DELETE /api/orders/* targets no backend route",
    color: COLORS.error,
  },
  {
    text: "[MISSING_ENV_KEY] error code reads env var `API_KEY` but it is not defined in .env/.env.example/docker-compose",
    color: COLORS.error,
  },
  {
    text: "[SCHEMA_COLUMN_DRIFT] error SQL references `users.name` but that column is not in the schema",
    color: COLORS.error,
  },
  {
    text: "  producer: migrations/002_drop_name.sql:2  consumer: backend/src/db.rs:3",
    color: COLORS.muted,
  },
  {text: "[ORPHAN_ENV_VAR] warning ... (4 warnings)", color: COLORS.warn},
];

const HOOK_LINES: Array<{text: string; color?: string}> = [
  {text: "$ # edited frontend/src/api.ts (breaking route change)", color: COLORS.accent},
  {
    text: "⚠ seam-mcp: 3 cross-boundary contract(s) broken by this edit",
    color: COLORS.error,
  },
  {
    text: "  [FIELD_REMOVED] OrderResponse.totalAmount has no matching field",
    color: COLORS.error,
  },
  {
    text: "  [MISSING_ENDPOINT] GET /api/legacy-orders/* targets no backend route",
    color: COLORS.error,
  },
  {
    text: "    producer: backend/src/models.rs:4",
    color: COLORS.muted,
  },
  {
    text: "    consumer: frontend/src/api.ts:8",
    color: COLORS.muted,
  },
];

const TOOLS = [
  "verify_seams",
  "trace_seam",
  "find_dead_contracts",
  "seam_map",
];

const clamp = {extrapolateLeft: "clamp", extrapolateRight: "clamp"} as const;

const useSceneFade = (duration: number, fadeFrames = 6) => {
  const frame = useCurrentFrame();
  const fadeIn = interpolate(frame, [0, fadeFrames], [0, 1], clamp);
  const fadeOut = interpolate(
    frame,
    [duration - fadeFrames, duration],
    [1, 0],
    clamp
  );
  return Math.min(fadeIn, fadeOut);
};

const TerminalChrome: React.FC<{
  title: string;
  children: React.ReactNode;
  accent?: string;
}> = ({title, children, accent = COLORS.border}) => {
  return (
    <div
      style={{
        width: 1560,
        borderRadius: 16,
        overflow: "hidden",
        border: `1px solid ${accent}`,
        background: COLORS.panel,
        boxShadow: "0 24px 80px rgba(0,0,0,0.55)",
      }}
    >
      <div
        style={{
          height: 54,
          display: "flex",
          alignItems: "center",
          gap: 10,
          padding: "0 22px",
          background: "#161b22",
          borderBottom: `1px solid ${COLORS.border}`,
        }}
      >
        {["#ff5f57", "#febc2e", "#28c840"].map((c) => (
          <span
            key={c}
            style={{
              width: 13,
              height: 13,
              borderRadius: 99,
              background: c,
              display: "inline-block",
            }}
          />
        ))}
        <span
          style={{
            marginLeft: 12,
            color: COLORS.muted,
            fontFamily: MONO,
            fontSize: 20,
          }}
        >
          {title}
        </span>
      </div>
      <div
        style={{
          padding: "26px 30px",
          fontFamily: MONO,
          fontSize: 21,
          lineHeight: 1.5,
          color: COLORS.text,
        }}
      >
        {children}
      </div>
    </div>
  );
};

const Backdrop: React.FC = () => {
  const frame = useCurrentFrame();
  const drift = (frame * 0.4) % 80;
  return (
    <AbsoluteFill style={{background: COLORS.bg}}>
      {/* subtle terminal grid */}
      <AbsoluteFill
        style={{
          backgroundImage: `linear-gradient(rgba(88,166,255,0.055) 1px, transparent 1px), linear-gradient(90deg, rgba(88,166,255,0.055) 1px, transparent 1px)`,
          backgroundSize: "80px 80px",
          backgroundPosition: `${drift}px ${drift}px`,
        }}
      />
      {/* red/green scene washes */}
      <AbsoluteFill
        style={{
          background: COLORS.error,
          opacity: interpolate(frame, [195, 205, 248, 255], [0, 0.07, 0.07, 0], clamp),
        }}
      />
      <AbsoluteFill
        style={{
          background: COLORS.success,
          opacity: interpolate(frame, [255, 262, 308, 315], [0, 0.06, 0.06, 0], clamp),
        }}
      />
      {/* top accent bar + progress */}
      <div
        style={{
          position: "absolute",
          top: 0,
          left: 0,
          right: 0,
          height: 6,
          background: COLORS.accent,
          opacity: 0.9,
        }}
      />
      <div
        style={{
          position: "absolute",
          top: 0,
          left: 0,
          height: 6,
          width: `${(frame / 420) * 100}%`,
          background: "#ffffff",
          opacity: 0.55,
        }}
      />
    </AbsoluteFill>
  );
};

const TitleScene: React.FC = () => {
  const frame = useCurrentFrame();
  const {fps} = useVideoConfig();
  const opacity = useSceneFade(60);
  const enter = spring({frame, fps, config: {damping: 18, stiffness: 120}});
  const cursor = Math.floor(frame / 8) % 2 === 0 ? "▋" : " ";
  return (
    <AbsoluteFill
      style={{
        opacity,
        alignItems: "center",
        justifyContent: "center",
        flexDirection: "column",
        gap: 26,
      }}
    >
      <div
        style={{
          fontFamily: MONO,
          fontSize: 118,
          fontWeight: 700,
          color: COLORS.text,
          letterSpacing: -3,
          transform: `translateY(${(1 - enter) * 20}px)`,
        }}
      >
        seam<span style={{color: COLORS.accent}}>-mcp</span>
        <span style={{color: COLORS.accent, fontSize: 72}}>{cursor}</span>
      </div>
      <div
        style={{
          fontFamily: MONO,
          fontSize: 38,
          color: COLORS.muted,
          opacity: enter,
        }}
      >
        Catch breaking drift before code ships.
      </div>
      <div
        style={{
          marginTop: 18,
          display: "flex",
          gap: 14,
          fontFamily: MONO,
          fontSize: 22,
          color: COLORS.muted,
        }}
      >
        {["SQL", "Rust", "TypeScript", "Python", "Go", ".env"].map((t) => (
          <span
            key={t}
            style={{
              border: `1px solid ${COLORS.border}`,
              borderRadius: 999,
              padding: "8px 18px",
              background: "rgba(88,166,255,0.06)",
            }}
          >
            {t}
          </span>
        ))}
      </div>
    </AbsoluteFill>
  );
};

const VerifyScene: React.FC = () => {
  const frame = useCurrentFrame();
  // Sequence starts at 60; frame-local 0-135.
  const cmd = "$ seam-mcp verify --root examples/broken-fullstack";
  const typedChars = Math.max(0, Math.min(cmd.length, Math.floor(frame * 2.2)));
  const showOutput = frame >= 35;
  const linesToShow = showOutput
    ? Math.min(VERIFY_LINES.length - 1, Math.floor((frame - 35) / 9))
    : 0;
  const opacity = useSceneFade(135, 4);
  const pulse = interpolate(frame, [55, 70, 135], [1, 1.03, 1], clamp);
  return (
    <AbsoluteFill style={{opacity, alignItems: "center", paddingTop: 150}}>
      <div style={{transform: `scale(${pulse})`}}>
        <TerminalChrome
          title="zsh — seam-mcp / examples/broken-fullstack"
          accent={frame > 55 ? COLORS.error : COLORS.border}
        >
          {!showOutput ? (
            <div style={{color: COLORS.accent}}>
              {typedChars < cmd.length ? cmd.slice(0, typedChars) : cmd}
              <span style={{opacity: Math.floor(frame / 5) % 2 ? 0.2 : 1}}>▋</span>
            </div>
          ) : (
            <>
              <div style={{color: COLORS.accent}}>{cmd}</div>
              {VERIFY_LINES.slice(1, linesToShow + 2).map((line, i) => (
                <div
                  key={i}
                  style={{
                    color: line.color ?? COLORS.text,
                    marginTop: i === 0 ? 10 : 2,
                  }}
                >
                  {line.text}
                </div>
              ))}
              {linesToShow >= 7 ? (
                <div
                  style={{
                    position: "absolute",
                    right: 70,
                    bottom: 70,
                    fontFamily: MONO,
                    fontSize: 26,
                    color: COLORS.error,
                    border: `2px solid ${COLORS.error}`,
                    borderRadius: 10,
                    padding: "10px 18px",
                    background: "rgba(13,17,23,0.9)",
                  }}
                >
                  schema <span style={{color: COLORS.muted}}>↔</span> SQL drift
                  detected
                </div>
              ) : null}
            </>
          )}
        </TerminalChrome>
      </div>
    </AbsoluteFill>
  );
};

const HookScene: React.FC = () => {
  const frame = useCurrentFrame();
  // Sequence starts at 195; frame-local 0-120.
  const fixed = frame >= 60;
  const lines = fixed
    ? [
        {text: "$ # frontend/src/api.ts fixed: total_amount + valid route", color: COLORS.accent},
        {text: "hook output: '' (empty = clean)", color: COLORS.success},
        {text: "hook output: '' (empty = clean)", color: COLORS.success},
        {text: "hook output: '' (empty = clean)", color: COLORS.success},
      ]
    : HOOK_LINES;
  const visibleCount = fixed
    ? lines.length
    : Math.min(lines.length, 1 + Math.floor(frame / 10));
  const opacity = useSceneFade(120, 4);
  const shake = !fixed && frame < 20 ? Math.sin(frame * 1.7) * (20 - frame) * 0.35 : 0;
  return (
    <AbsoluteFill style={{opacity, alignItems: "center", paddingTop: 150}}>
      <div
        style={{
          transform: `translateX(${shake}px)`,
          display: "flex",
          gap: 30,
          alignItems: "center",
        }}
      >
        <div
          style={{
            width: 360,
            fontFamily: MONO,
            color: fixed ? COLORS.success : COLORS.error,
          }}
        >
          <div style={{fontSize: 24, color: COLORS.muted, marginBottom: 12}}>
            {fixed ? "AFTER FIX" : "BREAKING EDIT"}
          </div>
          <div style={{fontSize: 58, fontWeight: 700, lineHeight: 1.08}}>
            {fixed ? "Hook goes silent." : "Caught in the edit loop."}
          </div>
          <div style={{fontSize: 23, marginTop: 18, color: COLORS.text}}>
            {fixed
              ? "Zero stdout, zero context burn, zero broken seams."
              : "Exact file:line on both sides — before the next tool call."}
          </div>
        </div>
        <TerminalChrome
          title="seam-mcp hook-post-edit (PostToolUse)"
          accent={fixed ? COLORS.success : COLORS.error}
        >
          {lines.slice(0, visibleCount).map((line, i) => (
            <div
              key={i}
              style={{
                color: line.color ?? COLORS.text,
                fontWeight: !fixed && i === 1 ? 700 : 400,
              }}
            >
              {line.text}
            </div>
          ))}
        </TerminalChrome>
      </div>
    </AbsoluteFill>
  );
};

const ToolsScene: React.FC = () => {
  const frame = useCurrentFrame();
  // Sequence starts at 315; frame-local 0-60.
  const opacity = useSceneFade(60, 4);
  return (
    <AbsoluteFill
      style={{
        opacity,
        alignItems: "center",
        justifyContent: "center",
        flexDirection: "column",
        gap: 34,
      }}
    >
      <div
        style={{
          fontFamily: MONO,
          fontSize: 30,
          color: COLORS.muted,
          letterSpacing: 2,
          textTransform: "uppercase",
        }}
      >
        Four MCP tools · one local binary
      </div>
      <div style={{display: "flex", gap: 24, flexWrap: "wrap", justifyContent: "center"}}>
        {TOOLS.map((tool, i) => {
          const appear = interpolate(frame, [i * 5, i * 5 + 10], [0, 1], clamp);
          return (
            <div
              key={tool}
              style={{
                fontFamily: MONO,
                fontSize: 36,
                color: COLORS.text,
                padding: "24px 34px",
                borderRadius: 16,
                border: `1px solid ${COLORS.accent}`,
                background: "rgba(88,166,255,0.10)",
                opacity: appear,
                transform: `translateY(${(1 - appear) * 18}px)`,
              }}
            >
              {tool}
            </div>
          );
        })}
      </div>
      <div
        style={{
          fontFamily: MONO,
          fontSize: 34,
          color: COLORS.accent,
        }}
      >
        api_frontend · schema_sql · env_config
      </div>
      <div
        style={{
          fontFamily: MONO,
          fontSize: 30,
          color: COLORS.muted,
        }}
      >
        stdio · offline · zero cloud · zero API keys
      </div>
    </AbsoluteFill>
  );
};

const CtaScene: React.FC = () => {
  const frame = useCurrentFrame();
  // Sequence starts at 375; frame-local 0-45.
  const opacity = useSceneFade(45, 4);
  const cmd = "cargo install seam-mcp";
  const typed = cmd.slice(0, Math.max(0, Math.min(cmd.length, Math.floor(frame * 1.4))));
  return (
    <AbsoluteFill
      style={{
        opacity,
        alignItems: "center",
        justifyContent: "center",
        flexDirection: "column",
        gap: 30,
      }}
    >
      <div
        style={{
          fontFamily: MONO,
          fontSize: 84,
          color: COLORS.text,
          fontWeight: 700,
        }}
      >
        seam<span style={{color: COLORS.accent}}>-mcp</span>
      </div>
      <div
        style={{
          fontFamily: MONO,
          fontSize: 38,
          color: COLORS.text,
          border: `1px solid ${COLORS.border}`,
          borderRadius: 14,
          background: COLORS.panel,
          padding: "22px 36px",
        }}
      >
        <span style={{color: COLORS.accent}}>$ </span>
        {typed}
        <span
          style={{
            color: COLORS.accent,
            opacity: Math.floor(frame / 5) % 2 ? 0.2 : 1,
          }}
        >
          ▋
        </span>
      </div>
      <div style={{fontFamily: MONO, fontSize: 28, color: COLORS.muted}}>
        github.com/astitvagarhewal-star/seam-mcp
      </div>
      <div style={{fontFamily: MONO, fontSize: 32, color: COLORS.success}}>
        Catch breaking schema/API drift before code ships.
      </div>
    </AbsoluteFill>
  );
};

export const SeamLaunch: React.FC = () => {
  const {fps} = useVideoConfig();
  // Keep `fps` referenced in this scope for future frame-rate-dependent tweaks.
  void fps;
  return (
    <AbsoluteFill style={{background: COLORS.bg}}>
      <Backdrop />
      <Sequence from={0} durationInFrames={60}>
        <TitleScene />
      </Sequence>
      <Sequence from={60} durationInFrames={135}>
        <VerifyScene />
      </Sequence>
      <Sequence from={195} durationInFrames={120}>
        <HookScene />
      </Sequence>
      <Sequence from={315} durationInFrames={60}>
        <ToolsScene />
      </Sequence>
      <Sequence from={375} durationInFrames={45}>
        <CtaScene />
      </Sequence>
    </AbsoluteFill>
  );
};
