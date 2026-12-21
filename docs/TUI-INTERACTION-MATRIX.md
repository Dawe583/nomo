# NOMO Rust TUI interaction and layout matrix

Issue #145 acceptance evidence. Every existing screen of the production Rust
client (`packages/tui-rs`), its keyboard and mouse paths, the polish-pass
changes that landed in the 2026-12 wave, and the verification evidence for
each row. Nothing here is aspirational: a row without evidence is marked
honestly, and no screen is invented.

Verification driver legend: a token such as `r52` names the PTY driver
`r52_verify.py` under `scripts/rust-tui-pty/`, run against the production
binary in a real PTY; `r153_154_155` names `r153_154_155_verify.py`; `cargo`
means the crate unit
suite (`cargo test`, 735 tests); `battery` means the visual matrix battery
(`scripts/rust-tui-pty/final_battery.sh`, 41/41 in the 2026-12-13 gate);
`gate` means the repo-wide `node scripts/src/check-tests.mjs` run of
2026-12-13 (25/26 suites green, the one failure proven a tree-motion artifact).

## 1. Main chat view (default screen)

| element | controls and paths | polish-pass changes | evidence |
|---|---|---|---|
| transcript | mouse wheel scroll, `/` opens search, `g` folds the section under the cursor, `[` `]` jump sections, minimap click/drag navigates | margin-aware geometry (wave 2a), transient streamed rows carry no settled source, selection/dismissal resets on real draft edits | cargo, battery, r47 |
| status strip | clickable chips (mouse) | width-tiered hints (r48 wave), running_indicator motion, approval_pulse on approvals | cargo, r48, r59, r61 |
| composer entry | `i` opens, plain typing when focused | multi-row draft composer (wave 2b), pixel-height contract 184.5 px default (issue 145) | cargo (5 focused tests), r52, r53 |
| minimap rail | click jumps, press-drag scrubs, release clamps | rides the inner panel edge at columns-1, margin-aware hit/drag math | cargo, battery |
| notice band | auto-expires, informational only | band-aware body budget, toasts cost exactly one transcript row each | cargo, battery |
| toast stack | click a painted toast row dismisses it, Ctrl+B dismisses the newest; sticky danger/pending do not auto-expire | TS DEFAULT_TOAST_LIMITS ported exactly; right-aligned, 60x18 visibility gate | cargo, battery |
| right-edge rail | renders automatically when operational content exists (todos, subagents, run receipt, approval countdown, composer tone); no toggle key; a running session never shows the failed-run rail | full rail port from workspace.ts, redacted tool detail, sanitized titles | cargo, battery |
| pet | `/pet on|off|dock|perch` plus bare state report, Alt+N toggle, splash at boot; auto placement docks at the composer rail when the terminal has room and perches in the header otherwise | splash owns the frame for 900 ms once per process, any key dismisses; full TypeScript placement system with the shared persisted preference | r51, battery |

## 2. Composer (readline)

| control | action | evidence |
|---|---|---|
| Enter | submit with fresh idempotency key; empty never emits | r52, cargo |
| Ctrl+J / Alt+Enter / Shift+Enter / Ctrl+Enter, backslash+Enter | newline insertion | r52 |
| Esc / Ctrl+C | close without submitting | r52 |
| arrows/Home/End, Backspace/Delete, Ctrl+A/E | base editing | r52 |
| Alt+Left/Right, Ctrl+Left/Right, Alt+B/F | punctuation-aware word jumps | r52 |
| Ctrl+W / Alt+D, Ctrl+U / Ctrl+K | kill operations, 16-entry ring with same-direction concatenation | r52 |
| Ctrl+Y / Alt+Y | yank and yank-pop rotation | r52 |
| Ctrl+_ / Ctrl+Shift+Z | single-slot undo/redo | r52 |
| Ctrl+T, Ctrl+] / Ctrl+Alt+] | transpose, char jump forward/backward | r52 |
| Up/Down | vertical movement; history while empty or unedited recall | r52 |
| Ctrl+Up/Down | paragraph movement | r52 |
| bracketed paste | inserts at cursor | r52 |
| Alt+Shift+C | copy draft: OS clipboard first, OSC52 fallback, outcome on notice band | r33 |
| Ctrl+Q | queue one draft while a run is active | cargo |

Draft persistence: drafts survive session switching keyed per session, the
new-session draft lives under its own key; `r53` verifies across restart.

## 3. Slash menu and command palette

| element | controls | polish-pass changes | evidence |
|---|---|---|---|
| slash menu | typing `/` filters, Enter executes, Esc closes without closing the composer, second Esc closes the composer | width 100+ splits list + preview pane (max 40 cells, ~34% inner width) with group, id and hint (wave 3) | cargo, r48 |
| command palette | Ctrl+P opens, wire palette commands | palette preview rows | cargo, battery |

## 4. Panels and overlays

All panels close on their own key or Esc, scroll with j/k plus
Up/Down/PgUp/PgDn where noted, and reset session-scoped state on session
change. Unmeasured values render as honest absence (n/a or words), never
fabricated zeros.

| screen | open path | content | evidence |
|---|---|---|---|
| usage / token activity | `u` or /cost or /usage | session-scoped usage records, composition charts | r18, cargo |
| runs | `R` or /runs | workspace run states, deriveRunState glyphs, reconcile-required flagging | r34, cargo |
| health | `h` or /health | subsystem verdicts, summary before rows | r35, cargo |
| tools | `T` or /tools [filter] | session tool catalog with schemas, Enter expands, truncation stated in words | r36, cargo |
| memory | `M` or /memory | workspace memory counts | r37, cargo |
| context | `C` or /context | session context facts | r37, cargo |
| policy / permissions | `Y` or /policy or /permissions | connector consent | r37, cargo |
| projects | `J` or /projects | project rows newest first; /project ID selects for new sessions only | cargo |
| documents | `D` or /documents | managed documents, undo preview with j/k then u | r20, r23a, r31 |
| ledger evidence | `l` or /ledger | workspace chains | r19, cargo |
| status detail | /status | status overlay | cargo |
| approvals | /approvals | approval inbox, hold/deny/approve flow | r49 |
| help | ? or /help | key reference overlay; below 24 columns or 8 rows a compact Help/Esc indicator fits the viewport, freezes hidden keyboard and wheel scrolling, restores the same position when grown, and Escape returns to the intact draft; clipped safely at tiny sizes | cargo, r153_154_155 |
| theme | /theme [color|symbol] [list|preview|reset|save|forget] | session-only switching and reset; save records only versioned palette id in local TUI state; forget removes it without altering the active palette; NOMO_TUI_THEME wins; invalid or unwritable state falls back safely | cargo, r153_154_155 |
| todos | rail-integrated | todo.updated wire events, tool-kind rows | cargo, battery |
| subagents | rail-integrated | id/title/model/status rows | cargo, battery |

## 5. Mutation flows with confirmation

| flow | path | semantics | evidence |
|---|---|---|---|
| compact | /compact, y applies | drift-checked tail seq in the confirmation | r23cd |
| share | /share, y applies | paged transcript preview, redacted document, digest-confirmed export | r25, r40 |
| retry | /retry [SEQ], y confirms | branches at target seq, fixed TS prompt, fresh key | r38 |
| rewind / recovery | panel flow | recovery mutations | r27 |
| settings write | /settings key value writes directly; row activation in the panel (Enter/Space or double-click) opens the edit overlay pre-filled, a full composer - Enter emits the patch, Esc cancels | server validates against registry ranges, never a clamp; Retry base delay displays with the `ms` suffix in wide and compact layouts while the editor keeps the raw integer | r21, r23b, r153_154_155 |
| rename | /rename T | free text verbatim | r23cd |
| archive | /archive | no confirmation, browser opens at acceptance | r45 |
| model select | `m` browser or /model exact-id | new sessions only, footer shows next while diverged | r42, r50 |
| revoke-agent | /revoke-agent | agent access mutation | r44 |
| project access | `P` reopens pending confirmation | confirmation overlay's y applies | cargo |

## 6. Browsers

| screen | path | controls | evidence |
|---|---|---|---|
| sessions browser | `o` or /sessions | sections, filter, inspector, run-detail view | r45 |
| model browser | `m` | filter, navigate, Enter sets default for new sessions | r42, r50 |

## 7. Degradation and honesty surfaces

| surface | behavior | evidence |
|---|---|---|
| narrow terminal | every wire panel degrades honestly below width thresholds | narrow_verify |
| disconnect | honest disconnect path on EOF | r22b, r22b_eof |
| client-local surfaces | batch of local-only commands | r32, r41, r43 |
| streamed answers | no duplication, reasoning channel separated | r47 |
| mouse selection | press-drag-release extraction, double-click word expansion, reverse-video compositing | r60, cargo |
| settings mouse | click interaction in the settings panel | r60 |
| learned rules | server-mined rules surface | r46 |

## 8. What this wave changed per screen (polish pass summary)

Wave 2a: inset chat panel, margin-tier geometry shared by paint, scroll math
and hit-tests. Wave 2b: multi-row draft composer, word-preferred wrap,
blank-document-edge padding, draft rows steal body rows. Wave 3: slash
palette preview, list+preview split at width 100+. Follow-up: composer pixel
height contract 184.5 px default with env override (issue 145 requirement 1),
motion integration (running_indicator, approval_pulse, type_cursor, gauge),
toast stack integration, mouse selection integration, full right-edge rail
port, splash frame at boot. Issue 153 stores and forgets the saved color
palette without changing session-only switching, issue 154 shows the Retry
base delay unit in wide and compact Settings, and issue 155 keeps compact Help
visible with frozen hidden scrolling and a restored position.

## 9. Honest gaps

- The Prime Agent reference measurement at matched terminal configuration:
  the TypeScript implementation is the reference implementation here; its
  123 px default was measured against its own frame math and the Rust port
  mirrors the exact quantization. No separate Prime Agent binary measurement
  exists in this repository; the documented target is the TypeScript
  contract value scaled exactly as requested.
- Screenshots are PTY-captured text frames, not pixel images; the battery
  asserts on the emitted cell grid, which is the terminal truth.
