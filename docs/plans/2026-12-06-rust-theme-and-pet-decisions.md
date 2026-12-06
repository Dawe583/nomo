# Rust TUI remaining parity decisions, 2026-12-06

Status: decision record, not implemented. The Rust client is the default
`nomo tui` surface. Accept mode landed 2026-12-06 (commit ad7f9914); the items
below are the remaining TS/Rust divergences found by a read-only parity audit.

## Remaining divergences

| Item | Current Rust behavior | TS reference | Decision needed |
|---|---|---|---|
| Color themes | `/theme` switches unicode/ascii symbols only; transcript and minimap colors are hardcoded ratatui colors | `packages/cli/src/tui/theme-config.ts` defines six themes: `default`, `paper`, `dark`, `high-contrast`, `solarized-light`, `solarized-dark` | Product scope: port all six palettes or a subset |
| Pet (`/pet`) | Honest notice; no render surface | `packages/cli/src/tui/pet.ts` animated NIB with dock/perch placement | Product scope: the Rust client has no motion frame, so this is a larger feature |
| Model picker pane | Single list; Shift+Tab is swallowed | TS cycles providers/models panes with Tab | Decide whether to add a provider/model pane split |

## Color theme implementation sketch

Source of truth: `packages/cli/src/tui/theme-config.ts:5-18,85-103,404-513`.

1. Add `packages/tui-rs/src/theme.rs` with `ColorTheme` (six exact ids),
   `ColorPalette` (16 RGB fields: `bg, fg, user, accent, muted, border, rule,
   success, warning, error, info, r0-r3, ink`) and `UiTheme`.
2. Resolve color enablement exactly like TS `caps.ts`: `NOMO_TUI_COLOR=0`
   wins, otherwise `NO_COLOR` disables unless `FORCE_COLOR` is positive.
   Never paint a background; use foreground styles only.
3. Thread `&UiTheme` through `FrameOptions`, transcript role styles, minimap
   tones and status accents. No globals or `OnceLock`.
4. Extend `/theme` to `list`, `<color> [symbol]`, `preview` and `reset`,
   keeping the existing symbol presets and honest errors.
5. Add Rust tests for parse/resolve, palette selection, no-background
   invariant and `/theme` outcomes.

## Evidence

- Full read-only theme specification: subagent report
  `/tmp/nomo-subagents-5/C.out` (ephemeral, not in git).
- Parity audit: `/tmp/nomo-subagents-4/A.out` (ephemeral, not in git).
- Current Rust render touchpoints: `packages/tui-rs/src/render.rs:1180-1265`,
  `:1474-1535`, `:3362-3455`; `packages/tui-rs/src/main.rs:896-901`,
  `:4410-4445`; `packages/tui-rs/src/slash.rs:4401-4470`.
