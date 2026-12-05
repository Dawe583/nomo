# NOMO cloud session handoff

> Canonical bootstrap for any session continuing NOMO work, especially Devin Cloud.
> Written 2026-11-25. The task graph `.nomo/work-state.json` is the work record;
> this file is the orientation. If they disagree, the graph wins.

## Read first, in this order

1. `AGENTS.md`, `AGENTS.local.md`, `.opencode/prompts/nomo-system.md`, `docs/agent-work-system.md`
2. `.nomo/work-state.json` - the task graph. A node is done only when its verifier output is quoted in its evidence.
3. `docs/plans/2026-11-25-nomo-24h-program-detailed.md` and `docs/plans/2026-11-25-nomo-master-workflow.md` - the active programs (TUI, harness, bandit/policy search, quality, product gates, measurement wiring)
4. `docs/superpowers/specs/2026-10-08-nomo-agent-identity-fleet-capability-map.md` - the product spec: run stop vs agent revoke vs fleet revoke, identity registry as revocation authority
5. `docs/memory/vault/start-here/NOMO Project Home.md` and `docs/memory/vault/governance/NOMO Memory Rules.md` - the project memory imported from the Obsidian vault

## Memory layout in this repo

- `.nomo/work-state.json` - task graph, one authorized writer per session
- `docs/memory/vault/` - snapshot of the Obsidian NOMO vault memory (start-here, governance, work-log). The vault itself is local-only; cloud sessions MUST write memory here or in the graph, never assume vault access
- `.ua/knowledge-graph.json` - understand-anything index of the codebase (5 598 nodes). Query it before grepping: nodes carry file paths, summaries, tags
- `.agents/skills/`, `.devin/skills/` - the full local skill set, copied for cloud parity
- `docs/CONTEXT.md`, `docs/DECISIONS.md`, `docs/STANDARDS.md` - authoritative repository contracts

## RESOLVED 2026-12-03: the pi surgery decision (2026-12-02) - outcome 3 executed

The operator chose the revert: surgery debris stashed as
"pi-surgery-debris-backup-before-revert-2026-12-03", the pi process was
stopped, and the flip landed on the clean tree (77847fbaf9, recorded in
c9ea1b80). The section below is kept as the original decision record.

## Original blocker text: the pi surgery decision (2026-12-02)

The pi agent's surgery (14 files in packages/cli/src/tui/ plus
packages/workbench/src/index.ts, uncommitted, authored 15:17-15:31, idle
since) deleted the workbench reactivity surface (subscribe plus
ledgerStatus, ledgerRevision, providerModelsProjection) with no
replacement: the TS TUI in the main tree cannot run and its tests fail
(64/64 transport failures on missing subscribe). Her backup patch lives
at .nomo/pi-surgery-backup-2026-12-02.patch and the original assessment
is docs/plans/2026-12-02-pi-surgery-integration.md. Three outcomes, all
human decisions: (1) pi's session resumes and completes the rewrite -
assessment says the missing reactivity then needs a designed replacement
in the new architecture; (2) hand-completion by another agent - the
assessment explicitly recommends against it (invisible design intent);
(3) revert the surgery wholesale, losing the multimodal work. Until one
is chosen, ALL wire-wave verification runs in /tmp/nomo-verify per the
runbook, and criterion 3's "TS frontend stays available" cannot be
demonstrated in the main tree. Surface this to the user before the flip
decision; it does not block the wave pipeline itself.

## Wave pipeline runbook (2026-12-02, for sessions continuing the migration)

The strangler migration runs as serialized waves because every wave owns
the same file set (tui-transport-server.ts, tui-protocol.ts, the rust crate,
one PTY driver). Parallel agents on the same files collide; do not attempt
parallel wave implementation. The cycle per wave:

1. Brief at /tmp/rNN-brief.md written by the integrating session against
   the decision log (docs/plans/2026-11-26-tui-protocol-boundary.md) -
   every surface classification and mutation analysis lives there in the
   R-numbered sections. Read them BEFORE designing anything new.
2. Implementation delegated to a task agent owning the wave file set.
   Verification MUST happen in /tmp/nomo-verify (clean worktree at
   origin/main): the main tree is mid-surgery by the pi agent and
   transport tests + workbench tsc fail there for foreign reasons. Mirror
   every touched file at the same path in both trees.
3. Integration by the main session: review the diff for the honesty
   contracts (absent never zero, totals honest, truncation visible),
   add the RUST_PALETTE entry in rust-frontend.ts, run the full PTY
   battery once per wave in the worktree, commit with exact gate outputs
   in the body, push.
4. Graph node per wave in .nomo/work-state.json with evidence; work log
   milestone appended.

Current queue (updated 2026-12-04, HEAD bbb3672c = post-flip distribution closure pushed):

THE FLIP IS DONE and its distribution path is closed. rust is the default
TUI frontend; install-nomo.sh and `nomo update` both build the client
(de142414), the TS interactive surface prints its deprecation notice on
boot (9ca9386c), and the missing-binary guidance names the real build path
(bbb3672c). All pushed to origin/main.

Exactly one item remains, and it is the operator's: the interactive smoke
(boot, send, approve, quit) in a real terminal. It is inherently human and
starts the TS deprecation horizon clock.

The smoke as a five-minute checklist, run from this checkout with the
release binary already built at `packages/tui-rs/target/release/nomo-tui`.
The binary is a build artifact: it was rebuilt 2026-12-05 (the previous one
was five days stale, missing waves r19-r46), but any crate commit since the
last build invalidates it again. When in doubt, refresh it first with
`(cd packages/tui-rs && cargo build --release --offline)`:

1. `node packages/cli/bin/nomo.mjs tui` in a real terminal (no --frontend
   flag: the rust client must be the default that boots).
2. Boot: the frame renders inside the terminal bounds, the status line
   shows the session and model, no deprecation notice (that notice is the
   TS surface's, not this one's).
3. Send: press `i`, type a short prompt, Enter. Tokens stream into the
   transcript; the frame never overflows the terminal while streaming.
4. Approve: trigger an approval (a tool call the policy gates) and press
   `a`. The approval resolves and the run continues; `d` denies.
5. Quit: `q` (or double Ctrl+D). The shell prompt returns with the
   terminal sane - no stuck alternate screen, no broken echo, no
   lingering bracketed paste.

Everything on that list is already machine-verified across the PTY
matrix (31 rust drivers, cargo 376, transport 61/61); the human pass
exists to catch what a harness cannot see, and one green pass starts the
clock. Nothing in the graph is blocked by
anything else: h17 needs human labels. rfs-p04-02 was resolved on 2026-12-04
without an Xcode machine: the suite was migrated to Swift Testing, runs on
CommandLineTools, and its first execution exposed and closed the companion
endpoint trailing-slash validation gap (ccf6e5b7). pi is resolved too: the
full repo suite ran to completion green on 2026-12-04 (19 suites, 4740
tests, 0 fail), evidence on the graph node.

Deferred quality question for whoever owns the crate after the ratatui
migration lands: `cargo clippy` reports 20 warnings on the crate today
(measured 2026-12-05). Gating clippy with -D warnings would fail the
battery immediately, and gating it without -D is toothless, so the
battery runs cargo test only. The crate is pi's lane until the ratatui
migration completes; the clippy standard is a coordination decision for
that landing, not something a parallel session should impose mid-flight.

Production deployment moved, operator action needed (found 2026-12-05):
the Vercel project transferred teams - it is now `sitespot/nomo`, the
old `void-tui.vercel.app` answers `DEPLOYMENT_NOT_FOUND`, and the live
production alias is `https://nomo-vercel-services.vercel.app` (200,
deployments green within minutes of each push, including the nitro
scan fix). Two server-side configurations did not survive the move:
`/api/models` answers 503 `setup_required` and `/api/demo/*` answers
`Public demo is not configured`. Restoring them is operator
infrastructure work: a read-only API probe on 2026-12-05 confirmed the
new project carries **zero environment variables** - everything the
deployment needs must be re-entered, not just the demo keys. The cloud
surface reads `NOMO_DATABASE_URL` / `NOMO_CONTROL_TOKEN` (account store
and owner access, without them `/api/models` stays 503),
`NOMO_ACCOUNT_SEAL_KEY`, `NOMO_PUBLIC_ORIGIN` (set it to
`https://nomo-vercel-services.vercel.app` or a custom domain so OAuth
callbacks register correctly), the Polar billing quintet if billing is
live, `NOMO_BRIDGE_TOKEN`, and for the public demo `NOMO_PUBLIC_DEMO=1`
plus `NOMO_DEMO_NVIDIA_KEY` and `NOMO_SECRET_KEY`. Until then the docs
still linking `void-tui.vercel.app` (BETA.md was corrected to the live
origin; historical records keep the old one) and the OAuth callback
URLs in docs/OAUTH-INTEGRATIONS.md describe the target state the
operator must re-register provider-side.

## Verified state at migration completion (2026-12-02)

The Rust TUI migration is complete. The production client is
`packages/tui-rs` (crossterm + ratatui, ~10k lines), wired through
`packages/cli/bin/nomo.mjs` with `--frontend rust` as the operator path.
The TypeScript `WorkspaceTui` is being retired by a separate surgery
(`docs/plans/2026-12-02-pi-surgery-integration.md`).

- Verified head: `1ec45ae9` and later; the parity battery
  `bash scripts/rust-tui-pty/final_battery.sh` passes all 16 wave drivers
  (r18-r33) plus the narrow terminal, cargo 229/229, transport 61/61,
  graph-check 0/0/0 in a clean worktree. r33 added the Ctrl+Y clipboard
  copy surface (OS ladder then OSC52, exact TS semantics) and folded in
  the rust-client review defect wave (width unification, sanitization
  span remap, UTF-16 caps, silent-drop reopen, search seq stability);
  notices now ride their own band row, the TS chat notice-band model
- Waves r0-r32 landed: transcript, composer, slash surface, approvals,
  markdown, minimap, mouse, model picker, usage, ledger, documents,
  undo, queue, in-flight join, rewind/recovery, document editing,
  client-local surfaces
- The byte-parity spike `scripts/tui-rs-spike` was retired 2026-12-02:
  byte-parity was experiment proof, never an invariant (DECISIONS.md)
- r22 reconnect: verdict is NO reconnect surface. Client and server are
  one process pair joined at lifetime; backpressure already rides
  streamDebt, a 1 MiB input cap, and bounded batch confirmations
- Open items: `--frontend rust` default flip (plan written, preconditions
  not met: pi surgery unlanded); h17 human reward labels (external);
  rfs-p04-02 Swift harness in TS (environment-blocked: no Xcode)
- pi surgery: the TypeScript tree rewrite is parked mid-flight in the
  main worktree. The operator decision lives in
  `docs/plans/2026-12-02-pi-surgery-integration.md`. pi's work is
  archived as `.nomo/pi-surgery-backup-2026-12-02.patch` (local, untracked)

## Product gates status (Track F)

- F1 later-session retrieval: DONE - opt-in `NOMO_SHARED_LEARNING_WORKSPACES` read-only union, digest names entry id + chain seqs, and retrieval hit accounting names carried entry ids without content
- F2 approval end-to-end: DONE - governed hold waits for confirmation, approval dispatches once, signed hold:approved evidence carries approvedBy, denial/restart/cancellation cannot release, and the TUI decision notice is pinned in the integration test
- F3 identity/fleet truth: DONE as the local-truth slice. TUI status shows the binding, `/revoke-agent` is confirmed and local, durable restart is tested including revocation without local session evidence; fleet-wide revoke remains honestly documented as unavailable until registry, node inventory, ack barrier and reconcile exist
- F4 provider release path: DONE - real provider smoke is verified through OpenRouter using locally configured credential material. Final output: `PASS provider-smoke: nvidia/nemotron-3.5-lightning:free answered in 1084 ms; reply 5 chars; usage prompt_tokens=23 completion_tokens=138 total_tokens=161.` No credential, prompt or response content is recorded

## Release decision after provider smoke (2026-11-26)

- Provider smoke is verified only for the OpenAI-compatible OpenRouter path named in F4. This is not a benchmark and not proof of OpenCode Zen availability.
- No release, tag, deploy, npm publication or hosted job was performed. G4 still needs an explicit owner decision on version target, changelog, tag and deploy path immediately before release.


## R0 terminal protocol boundary (2026-11-26)

- `packages/workbench/src/tui-protocol.ts` now defines the first versioned boundary for a future Rust or other terminal frontend: server-owned snapshots, paged transcript content, usage/provider/approval/palette state, validated operator intents and versioned server-event envelopes.
- Active panel and terminal capabilities are client-owned render context, not workbench state. Static session metadata deliberately excludes transcript text and event payloads.
- This is a contract only: no Rust implementation, production wiring, release, benchmark or migration has started. The byte-parity and strangler adoption gates are documented in `docs/plans/2026-11-26-tui-protocol-boundary.md`.
- Verified after the slice: focused protocol tests 8/8, `@nomo/workbench` typecheck exit 0, `@nomo/cli` typecheck exit 0.


## T20 transcript position indicator (2026-11-26)

- The sticky transcript breadcrumb now carries the exact visible row range and the number of transcript rows below the viewport while scrolled, without spending another frame row.
- This is a position indicator, not a minimap or virtual scrollback rewrite. The composer, review keys and exact frame shape are unchanged.
- Verified: focused TUI workspace suite 128/128, accessibility plus visual snapshots 16/16, `@nomo/cli` typecheck exit 0.


## T21 command palette aliases (2026-11-26)

- Palette fuzzy search now accepts a small audited set of operator aliases while rows still show only canonical slash commands. Preview data exposes aliases beside the command summary and usage shape.
- Verified: palette visual tests 4/4, palette-focused workspace tests pass, `@nomo/cli` typecheck exit 0.


## R1 bounded Rust Help spike (2026-11-26)

- `scripts/tui-rs-spike` is an isolated experiment using `ratatui` and `crossterm`; it is not wired into production launch paths.
- Verified byte-for-byte against committed canonical monochrome Help hashes at 40x12, 52x16, 80x24, 120x40, 160x45 and 200x48 for ascii, unicode and nerd arguments. The presets are identical because this Help surface uses shared glyphs.
- Honest limit: fixture content is hardcoded and there is no protocol client, input loop, scrollback, mouse, bracketed paste, approval flow or real PTY evidence. Rust is not adopted beyond this spike.
- Verified: `cargo test --offline --quiet` 1/1 and `node --test scripts/src/tui-rs-parity.test.mjs` 1/1.


## R1b Rust spike interactive PTY smoke (2026-11-26)

- The isolated Rust spike now also has an interactive `ratatui`/`crossterm` mode with raw mode, alternate screen, resize redraw and `q`/Esc exit. This is still not production wiring.
- Real PTY smoke passes at 40x12, 80x24 and 120x40: frame renders, terminal width does not overflow, alternate screen enters and restores, and `q` exits cleanly.
- Static byte parity remains green after the interactive-mode change.
- Honest limit: still no typed protocol client, transcript interaction, scrollback, mouse, bracketed paste, approval flow or adoption decision.


## R1c Rust snapshot-shaped input seam (2026-11-26)

- The isolated spike can read a versioned JSON snapshot shaped after the R0 contract. Serde validates the wire shape and version; the Help footer uses the snapshot session model and usage or session run-token count.
- Canonical fixture input preserves exact byte parity at all six sizes and for ascii, unicode and nerd arguments. Interactive PTY smoke now passes the fixture through the real terminal path as well.
- Rust unit evidence also proves changed snapshot values change the footer and an unknown protocol version is rejected.
- Honest limit: this is not a protocol client. There is no shared TypeScript/Rust schema validator, transport, transcript channel, intents, server events or production wiring.
- Verified: cargo test 3/3, `node --test scripts/src/tui-rs-parity.test.mjs` 1/1, `python3 scripts/src/verify-rust-spike-pty.py` matrix PASS.


## R0b read-only workbench snapshot adapter (2026-11-26)

- `tuiSnapshotFromWorkbench` adapts `allViews` and `approvals` into the protocol snapshot. Explicit session selection is required for a transcript; unknown sessions fail closed.
- The adapter normalizes approvals through the existing boundary, does not probe providers and keeps active view plus terminal capabilities outside server-owned state.
- Verified: protocol tests 10/10 and `@nomo/workbench` typecheck exit 0.
- Honest limit: in-process adaptation only; no transport server, event stream or production Rust wiring.


## R0c versioned NDJSON wire codec (2026-11-26)

- TypeScript now serializes and parses the versioned protocol envelope. Parsing validates the envelope and server-event wire shape; malformed JSON, wrong versions, unknown event types and invalid transcript event shape fail closed.
- The isolated Rust spike accepts either a bare snapshot or the same versioned snapshot envelope.
- Cross-language proof: TypeScript serialized the envelope, the TypeScript parser validated it, Rust consumed the file and reproduced the canonical 80x24 Help hash exactly.
- Verified: protocol tests 12/12, Rust cargo tests 5/5, Rust parity test 1/1.
- Honest limit: codec only; no streaming transport, intent channel, transcript subscription or production wiring.


## R2 bounded TCP transport proof (2026-11-26)

- `scripts/src/tui-protocol-fixture-server.mjs` serves validated versioned snapshot envelopes over loopback TCP using fixture data only.
- The isolated Rust interactive spike can connect to that server, consume NDJSON snapshots on a reader thread and redraw the footer when the model and run-token count change.
- Real PTY proof passes at 80x24: `fixture-model` appears first, then `transport-model` and `tokens 777`, width stays bounded, and `q` exits with terminal restore.
- Existing evidence remains green: protocol 12/12, cargo 5/5, parity 1/1, original PTY matrix PASS.
- Honest limit: fixture-only transport; no real Workbench event source, intents, transcript subscription, authentication, reconnect/backpressure policy or production wiring.


## R0d client intent envelope codec (2026-11-26)

- TypeScript now serializes and parses versioned client intent envelopes. Intent shape and idempotency remain owned by the existing `parseTuiIntent` validator.
- The isolated Rust spike can emit a versioned `view.select` intent for a validated protocol view. Cross-language proof parses the Rust output with the TypeScript codec and recovers the exact intent.
- Verified: protocol tests 14/14, cargo tests 6/6, parity test 1/1, TCP transport proof PASS.
- Honest limit: codec only; no server executes intents, no intent acknowledgement semantics are final and no production wiring exists.


## R2a adapter-backed fixture transport (2026-11-26)

- The TCP fixture server now generates snapshots by passing an in-memory `SessionView` projection through `tuiSnapshotFromWorkbench` rather than reading a hand-written JSON snapshot as truth.
- Real PTY transport proof remains green: `fixture-model` changes to `transport-model` and `tokens 777` over loopback TCP.
- Full TUI regression after the protocol and Rust slices: `pnpm run test:tui` exit 0, 550/550 Node tests pass, every PTY scenario at every size passes.
- Honest limit: still synthetic fixture state; no live Workbench event subscription, intent execution or production wiring.


## R2b real Workbench-backed bounded transport (2026-11-26)

- The fixture TCP server now creates a real isolated `Workbench`, registers two contract-shaped fixture host runners and starts two real host-only sessions through the normal consent path.
- Served snapshots are produced by `tuiSnapshotFromWorkbench(app, ...)`, so Rust consumes real Workbench projections rather than hand-built session objects.
- Real PTY proof passes at 80x24: footer changes from `host-fixture-a/host` to `host-fixture-b/host` and truthfully renders `tokens 0`.
- Verified: protocol 14/14, cargo 6/6, Rust parity 1/1, original PTY matrix PASS, real-Workbench transport proof PASS.
- Honest limit: host runners are local contract doubles; snapshots are selected after settlement rather than live event subscription; no intent execution, authentication, reconnect/backpressure policy or production wiring.


## R2c live Workbench status stream surface (2026-11-26)

- Rust now parses optional transcript pages and carries session status, page event count and latest sequence. Connected interactive mode renders those facts; the non-connected Help frame preserves exact canonical byte parity.
- The bounded server starts one real host-only Workbench run with delayed fixture events, polls the real projection every 100 ms and emits only changed validated snapshots.
- Real PTY proof passes: `host-fixture-live/host` appears, `status running` becomes `status idle`, truthful page count renders, rows stay bounded and terminal restore succeeds.
- Verified: protocol 14/14, cargo 6/6, parity 1/1, original PTY matrix PASS, live transport proof PASS.
- Honest limit: polling rather than subscription/invalidation; full snapshots only; transcript text not rendered; no intent execution, authentication, reconnect/backpressure policy or production wiring.


## R3 bounded bidirectional run.stop proof (2026-11-26)

- Rust connected mode now carries the active session id and sends a versioned `run.stop` client envelope when `s` is pressed. Protocol bytes share the TCP connection while terminal input remains local.
- The server buffers partial NDJSON lines, validates them with `parseTuiClientMessage`, executes only `run.stop` through the real Workbench and sends validated `intent.rejected` for unsupported or failing intents.
- Real PTY proof passes: `status running` appears, pressing `s` changes the live footer to `status cancelled`, token count stays truthful, width bounds and terminal restore hold.
- Verified: protocol 14/14, cargo 7/7, parity 1/1, original PTY matrix PASS, bidirectional transport proof PASS.
- Honest limit: exactly one control intent; no prompt submission, approvals, palette execution, generic acknowledgement semantics, authentication, reconnect/backpressure policy or production wiring.


## R4 bounded transcript text surface (2026-11-26)

- Rust connected mode now extracts the latest assistant transcript text from protocol pages and renders it live. Non-connected Help output preserves canonical byte parity.
- The real Workbench fixture emits `live transcript visible` before waiting; the PTY proof sees that text while running, then pressing `s` cancels the run through the validated `run.stop` intent.
- Verified: cargo 8/8, Rust parity 1/1, transport proof PASS, protocol 14/14, original PTY matrix PASS.
- Honest limit: narrow proof surface only; no scrolling chat, role separation, markdown rendering, paging, composer or production wiring.


## R5 bounded transcript rows (2026-11-26)

- Connected Rust mode now carries and renders the newest eight non-empty transcript rows in ascending order as bounded `kind text` rows.
- The rows use the same cell-width wrapping/padding pipeline and remain inside exact terminal bounds; non-connected canonical Help parity stays unchanged.
- Verified: cargo 8/8, transport proof PASS, Rust parity 1/1, original PTY matrix PASS, protocol 14/14.
- Honest limit: proof surface only; no scrolling, role styling, markdown, pagination controls, composer or production wiring.


## R6 connected transcript viewport (2026-11-26)

- Connected Rust mode is now a live Chat proof surface: protocol transcript rows replace static Help content, are wrapped through the same cell-width pipeline and start pinned to the bottom.
- The client keeps the newest 100 non-empty transcript events and supports `Up/Down`, `k/j`, `PageUp/PageDown`, `Home/End` and `g/G`; footer shows compact scroll state and correct live keys.
- The fixture run emits 30 assistant rows. Real PTY proof scrolls to `tool Host run started` / `live transcript 00`, returns to bottom, then cancels through `run.stop`.
- Verified: cargo 9/9, transport proof PASS, Rust parity 1/1, original PTY matrix PASS, protocol 14/14. Canonical non-connected Help parity is unchanged.
- Honest limit: transcript viewport proof only; no markdown, role styling, focus model, composer, horizontal virtualization or production wiring.


## R7 incremental transcript and session streaming (2026-11-26)

- Server sends one initial full snapshot, then granular validated `transcript.appended` and `session.updated` events while the selected session remains append-only. Session change or sequence regression falls back to a full snapshot.
- Rust now stores sequence-bearing transcript rows, deduplicates/applies incremental events, caps retained rows at 100 and updates session facts without replacing the whole projection.
- Real PTY proof passes after scroll top/bottom and `run.stop`; because later full snapshots are not sent in the normal path, the visible incrementally arriving rows prove the granular wire path.
- Verified: cargo 10/10, transport proof PASS, Rust parity 1/1, original PTY matrix PASS, protocol 14/14.
- Honest limit: still polling-based; no Workbench invalidation subscription, usage/provider/approval increments, composer, authentication, reconnect/backpressure policy or production wiring.


## R8 event-driven Workbench invalidation (2026-11-26)

- Workbench now has additive `subscribe(listener)`: notifications are coalesced into a later microtask, never fired inside a partial mutation, and listener failures are contained.
- Persistence and session transcript events invalidate subscribers. The fixture server no longer polls; subscription invalidation drives projection diffing and granular `transcript.appended` / `session.updated` transport events.
- Real PTY proof passes with polling removed: transcript rows arrive, `g/G` scrolling works, `s` cancels and terminal restore holds.
- Verified: Workbench typecheck PASS, subscription test 1/1, host-run tests 2/2, protocol 14/14, cargo 10/10, Rust parity 1/1, original PTY matrix PASS, transport proof PASS.
- Honest limit: invalidation is coalesced rather than typed end-to-end; usage/provider/approval incremental handling, composer, authentication, reconnect/backpressure policy and production wiring remain absent.


## R9 bounded composer and session.create proof (2026-11-26)

- Rust connected mode now supports `i` prompt input with bounded editing, Escape cancel and Enter submit. Submission serializes validated `session.create` with a fresh idempotency key; `q` remains text while composing.
- The fixture server deduplicates creation by idempotency key, starts a real host-only Workbench run using the prompt as its task, switches the projected active session and emits validated `intent.accepted` after the run exists.
- Real PTY proof passes the full chain: scroll/cancel initial run, type `hello rust composer`, submit it and observe `assistant live transcript visible: hello rust composer`.
- Verified: protocol 14/14, cargo 11/11, Rust parity 1/1, original PTY matrix PASS, transport proof PASS.
- Honest limit: fixture executor proves protocol/idempotency/projection switching, not provider-backed session creation; no cursor movement, paste, multiline input, validation display, model selection or concurrent-create ordering.


## R10 bounded session selection and projection switching (2026-11-26)

- Protocol now validates `session.select` as projection control, without an idempotency key because it is not a domain mutation.
- Rust keeps the snapshot session list, cycles it with `[`/`]`, sends versioned selection envelopes and resets scroll when projection changes.
- Fixture server validates the selected id, switches active projection and publishes immediately; creation publish is deterministic too.
- Real PTY proof creates a second session, moves to the initial cancelled run with `[` and back to the created run with `]`, observing distinct final transcript rows across wrapping.
- Verified: protocol 14/14, Workbench typecheck PASS, cargo 12/12, Rust parity 1/1, original PTY matrix PASS, transport proof PASS.
- Honest limit: no session manager, fuzzy search, titles, ordering control, multi-client ownership, unread markers, transcript paging or production semantics.


## R11 composer editing, bracketed paste and control-safe rendering (2026-11-26)

- Rust composer is cursor-aware: Left/Right/Home/End, Backspace/Delete, Ctrl+U clear, Unicode-boundary-safe insertion and shared bounded typing/paste path. Display uses `▏` as insertion marker.
- Interactive mode enables bracketed paste and disables it before terminal restore. `Event::Paste` inserts payloads instead of interpreting them as keystrokes.
- Control-safe rendering maps newline/carriage return to `⏎` and other controls to spaces, preventing exact-row corruption. Real PTY proof pastes `hello\nrust composer`, submits it and observes the sanitized row in the live Workbench transcript.
- Verified: protocol 14/14, cargo 13/13, Rust parity 1/1, original PTY matrix PASS, transport proof PASS.
- Honest limit: no terminal cursor positioning, selection, undo, clipboard integration, word movement, multiline editor viewport or soft-wrapped editing. Alt+Enter is terminal-dependent; bracketed paste is the proven multiline path.


## R12 semantic transcript label styling (2026-11-26)

- Connected Rust mode now styles first transcript role tokens semantically: assistant/user/tool/error/usage get distinct foreground colors when enabled and bold/dim emphasis otherwise. No background is painted; continuation text and user-authored content stay unstyled.
- Static canonical rendering remains plain and byte-stable; styling exists only in connected interactive mode.
- TestBackend proof verifies exact text preservation and expected role-label style. Real PTY transport, original PTY matrix, cargo, protocol and parity gates pass.
- Verified: protocol 14/14, cargo 14/14, Rust parity 1/1, original PTY matrix PASS, transport proof PASS.
- Honest limit: no theme palette/configuration, markdown highlighting, style-aware wrapping, contrast audit or theme persistence.


## R13 transcript scrollbar and viewport position (2026-11-26)

- Connected Rust transcript view now renders a bounded right-edge scrollbar only when content overflows: `│` track and `█` proportional thumb. Bottom-pinned scroll puts the thumb at the bottom; maximum scroll puts it at the top.
- The marker uses existing trailing padding, so transcript width and exact terminal geometry are unchanged. Canonical non-connected Help parity remains unchanged.
- Unit assertions cover thumb position and exact width; real PTY transport asserts the thumb in the live scrolling transcript.
- Verified: cargo 14/14, transport proof PASS, Rust parity 1/1, original PTY matrix PASS, protocol 14/14.
- Honest limit: positional scrollbar only; no minimap content, mouse hit target, drag behavior or unread marker.


## R14 anchored scrollback under live append (2026-11-26)

- Rust connected viewport now keeps a nonzero scroll position anchored when new wrapped rows arrive; scroll `0` still follows the bottom. Session changes reset to bottom because they replace the transcript.
- Fixture host emits bounded heartbeat rows while waiting. Real PTY proof scrolls to the oldest row, waits through live appends and verifies the oldest row remains visible before returning to bottom.
- Verified: cargo 15/15, transport proof PASS, Rust parity 1/1, original PTY matrix PASS, protocol 14/14.
- Honest limit: row anchoring only; no unread/new-message pill, per-event anchoring across width/wrapping changes, mouse interaction or production chat behavior.

## R15 live application chrome (2026-11-26)

Live application chrome now shows status and session position in the connected Rust header, with compact key hints. Canonical Help parity is unchanged. Evidence: cargo 15/15; transport PASS; parity 1/1; PTY matrix PASS; protocol 14/14. Limit: proof chrome only, no production wiring.

## R16 mouse wheel scrollback (2026-11-26)

The connected Rust proof now enables mouse capture, maps wheel up/down to three-line scrollback movement, and disables capture before terminal restore. Real PTY proof uses SGR wheel sequences to reach the oldest transcript rows and return to bottom. Evidence: cargo 15/15; transport PASS including mouse wheel; PTY matrix PASS; parity 1/1. Limit: wheel scrolling only, no click/drag/selection/production wiring.

## U1 TypeScript TUI completion audit (2026-11-26)

TypeScript TUI completion audit recorded. Original T1-T18 plus transcript-position and palette-alias work is already done; remaining work is integration/retirement of orphaned minimap/chat-markdown/run-activity modules, selective terminal-native gaps, unread/application-chrome polish and final audit. Rust is deferred by owner decision.

## U2 shared inline Markdown wiring (2026-11-26)

`chat-markdown.ts` is no longer orphaned: it now owns the safe strong/code inline-Markdown span splitter and `workspace.ts` consumes it. The obsolete unused whole-line helper was removed in-place; user-authored text and rendered frames are unchanged. Evidence: CLI typecheck exit 0; focused workspace/a11y/visual snapshot tests 144/144. No visual snapshot accepted.

## U3a minimap primitives (2026-11-26)

The orphaned minimap module is now a tested primitive: exact-height one-cell rendering, row-to-event mapping, approval precedence, sequence gaps, unicode and complete ASCII glyphs. Evidence: CLI typecheck exit 0; focused minimap tests 4/4. It is not yet wired into Chat.

## U3b Chat minimap wiring (2026-11-26)

Chat now wires the tested minimap as a one-cell positional edge from 72 columns when a real conversation exists. The transcript is wrapped one cell narrower, mouse selection treats the edge as chrome, ASCII uses ASCII glyphs, and 40-column frames are unchanged. Intended visual change reviewed at 80x24 before accepting snapshots. Evidence: CLI typecheck exit 0; focused workspace/parity/a11y/visual/minimap tests 251/251; 120 visual snapshot hashes accepted intentionally.

## U4 shared run activity helpers (2026-11-26)

`run-activity.ts` is no longer an orphaned duplicate formatter: it now owns shared tool-payload record guarding, secret redaction, private-reasoning key filtering and output extraction used by `workspace.ts`. The canonical redaction preserves private-key-block and credential/token handling. Evidence: CLI typecheck exit 0; run-activity tests 2/2; focused workspace/parity/a11y/visual tests 247/247; frames unchanged.

## Full PTY matrix checkpoint (2026-11-26)

Full TypeScript TUI PTY matrix after the minimap and run-activity consolidation: PASS for every scenario at 40x12, 80x24, 120x40, 160x45 and 200x48, including terminal restore, bracketed paste, mouse and exit paths.

## U5a OSC52 clipboard primitive (2026-11-26)

OSC52 clipboard primitive added and tested: exact UTF-8 round trip through base64, safe payload alphabet, explicit empty/oversize refusal. It is not yet wired into the runner fallback. Evidence: CLI typecheck exit 0; clipboard tests 2/2.

## U5b OSC52 clipboard fallback (2026-11-26)

Prompt and mouse-selection copy now use the OS clipboard first and fall back to a bounded user-initiated OSC52 terminal sequence only after system clipboard failure. The UI says “sent to terminal clipboard” for OSC52 because the terminal does not acknowledge acceptance. Oversize copies fail closed. `writeGraphics` now treats Node backpressure as queued output rather than failure. Evidence: CLI typecheck exit 0; clipboard/runner/terminal unit tests 7/7; focused workspace/parity/a11y/visual/terminal tests 258/258; full PTY matrix PASS at every scenario and size.

## U6a minimap navigation geometry (2026-11-26)

Minimap mouse-navigation geometry is now published and tested: exact outermost column/body band, proportional inverse mapping, endpoint clamping and drag clamping. No mouse behavior or frame output changed yet. Evidence: CLI typecheck exit 0; minimap mouse tests 3/3; focused workspace/parity/visual tests 233/233.

## U6b interactive minimap navigation (2026-11-26)

Chat minimap is now interactive: a plain left click or drag on the one-cell edge proportionally jumps/centres the transcript, clamps drags inside the band and restores live-follow at the bottom. Text selection still treats the edge as chrome. Evidence: CLI typecheck exit 0; minimap mouse/terminal lifecycle tests 7/7; focused workspace/parity/terminal/visual tests 244/244; no visual snapshot change.

## U6c minimap navigation discoverability (2026-11-26)

Interactive minimap navigation is now discoverable in Help and the design contract: chat help names minimap click/drag, scroll help names it beside PgUp/PgDn and /bottom, and DESIGN.md records that the edge is both non-selection chrome and a proportional navigation control. The 80x24 frame was reviewed and text shortened to avoid needless wrapping. Evidence: CLI typecheck exit 0; focused workspace/a11y/visual/minimap-mouse tests 148/148; 120 visual snapshots intentionally refreshed for the four Help text changes.

## U6d application chrome and unread audit verdict (2026-11-26)

Application chrome/unread audit verdict: no additional chrome layer is justified. Unread/new-output coverage already exists through the sticky transcript breadcrumb, exact `first-last/total` position and explicit `N below` count while scrolled up; unified chrome already exists through the persistent `NOMO <panel>` frame title across panels and the Chat header/footer/task rail. Adding another bar or unread pill would duplicate existing facts and cost rows. The real implementation gap found in this audit was minimap discoverability/navigation, completed in U6a-U6c.

## U7a atomic PTY fixture state (2026-11-26)

PTY fixture state is now published atomically with temp-file write plus rename. Root cause of the two intermittent matrix failures was a non-atomic state rewrite every 100 ms: the Python reader could catch a partial JSON file, treat it as `{}` and misread missing `undos`/`dispatched` fields as a mutation or double dispatch. Isolated Undo reproduction passed 5/5 before the fix, but the full matrix then exposed the same race in Approval. After the atomic-write fix the full PTY matrix passed every scenario at every size.

## U7b paired perf scaling measurement (2026-11-26)

Perf scaling measurement is now paired and median-based. The full CLI suite exposed a harness measurement flake: one unpaired cold-build phase could run under different CPU load and produce a false superlinear ratio even though isolated runs passed 5/5 at 1.57x-2.06x. The test now interleaves small/large cold builds across five pairs and compares the paired median; a real quadratic pass still approaches 4x. Evidence: CLI typecheck exit 0; focused perf budget 2/2, rows exactly 2.00x and paired median time 2.02x.

## U7 final TypeScript TUI verdict (2026-11-26)

The scoped TypeScript TUI upgrade track is complete. The formerly orphaned modules are integrated, Chat has a positional interactive minimap, clipboard copy has a bounded OSC52 terminal fallback, unread/context state remains covered by the existing sticky positional breadcrumb and panel chrome, and the two harness races found during final verification were fixed at their root causes rather than hidden.

Final evidence on this checkout: CLI typecheck exit 0; full CLI suite 901/901 passing; focused perf budget 2/2 with steady-state p95 4.44 ms at 200x48 and 3.38 ms at 80x24 against a 50 ms budget; transcript row scaling exactly 2.00x with paired median time 2.02x; full PTY matrix PASS for every scenario at 40x12, 80x24, 120x40, 160x45 and 200x48, including bracketed paste, mouse, terminal restore and exit paths; work graph 0/0/0; doc-truth 9/9; `git diff --check` exit 0. The only dirty worktree entry is the protected `nomo-web` submodule/dirty marker, which was not touched.

Deliberate residual non-goals: cell-level damage tracking and scroll-region optimization remain deferred because measured frame cost has a large margin; terminal-specific tmux/OSC52 passthrough negotiation and clipboard readback remain out of scope because terminals do not portably acknowledge clipboard acceptance; production Rust wiring and R16 reconnect/backpressure remain deferred by owner direction. These are documented non-goals, not hidden incomplete work.

Out-of-scope product blockers remain: H16 synthetic intake is complete; use of private or production runs still requires explicit operator approval and review. H17 needs independent human preference labels and representative human-labelled held-out validation. G1 synthetic local training feasibility is complete. G3 needs explicit paid-benchmark authorization; G4 needs owner release/version/tag/deploy decisions. Real-service E2E, distribution/publication and physical device evidence are separate release-readiness lanes, not missing pieces of this TypeScript TUI track.

## E1 real-service E2E audit baseline (2026-11-26)

Real-service E2E audit baseline: `scripts/src/verify-managed-postgres.mjs` is a strong opt-in real PostgreSQL verifier, but it is not self-provisioning; it requires `NOMO_RECOVERY_DATABASE_TEST=1` and a direct `DATABASE_URL` whose database is exactly `void_gui_upgrade_preview`. This machine has Homebrew PostgreSQL 17 binaries (`postgres`, `initdb`, `pg_ctl`) but no server listening on 127.0.0.1:5432, so the smallest unblocked slice is a temporary initdb/pg_ctl disposable Postgres harness. Docker, podman, MinIO, s3rver and LocalStack are absent. Existing S3 inverse/drift coverage uses fake clients, so real S3-compatible storage remains unproven locally. No code or service state was changed in this audit.

## E2 disposable PostgreSQL real-service slice (2026-11-27)

Disposable PostgreSQL real-service slice is implemented and verified locally. `scripts/src/disposable-postgres.mjs` now creates a unique loopback-only PostgreSQL 17 cluster with initdb/pg_ctl, creates the exact `void_gui_upgrade_preview` test database, starts the loopback-only Neon websocket proxy, injects scoped disposable credentials into one child command, redacts them from output and destroys the cluster afterwards. `scripts/src/local-postgres-wsproxy.mjs` implements the v1/v2 websocket transport with remote-target refusal and graceful close propagation. Evidence: focused wrapper/proxy tests 9/9; simple Neon probe SELECT 1 passed byte-for-byte through the proxy; real managed PostgreSQL verifier exit 0 with every crash/recovery/serialization/deadlock/metadata/network-partition check passing; full `check-cloud-integration` exit 0 with SQL scenarios 5/5, managed cloud PASS and the same real PostgreSQL verifier PASS. Two latent harness bugs were fixed at root cause: the direct partition probe now passes the disposable password, and the provider fixture returns explicit finish reasons. S3-compatible real storage remains unproven because no local S3 service exists and nothing was installed.

## E4 S3-compatible service audit (2026-11-27)

S3-compatible real-service audit: no independent disposable S3 service is available locally. Verified absent: MinIO, s3rver, LocalStack, Garage, rclone, SeaweedFS, Ceph/radosgw, Docker, Podman, Colima and OrbStack; Python moto/minio/boto3 are absent too. Installing one is not authorized. The repository already has a real AWS SDK v3 adapter in `packages/cli/src/s3.ts` and replay wiring behind `NOMO_S3_ENABLED=1` plus optional loopback/compatible `NOMO_S3_ENDPOINT`, but no live endpoint proof. Existing connector tests use in-process fakes, so they do not exercise HTTP/XML, path-style endpoints, AWS SDK response parsing, conditional-write behavior or the CLI subprocess. `S3SnapshotStore` also uses a narrower snapshot-client shape than the connector executor, so it is not a drop-in real adapter boundary. The honest unblocked increment is a loopback S3 wire-protocol fixture driven by the real AWS SDK: it can prove adapter/replay mechanics while explicitly not certifying MinIO/AWS/S3-compatible service semantics.

## E5 S3 loopback wire replay verification (2026-11-27)

S3 loopback wire-protocol replay is verified. `scripts/src/local-s3-fixture.mjs` is a loopback-only unversioned subset fixture; it requires a SigV4-shaped Authorization header but deliberately does not validate the signature and is not independent MinIO/AWS certification. `packages/cli/src/s3.ts` now honors scoped `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and optional session token from its injected environment. Evidence: focused fixture/executor tests 4/4, CLI typecheck passed, and `node scripts/src/verify-s3-wire.mjs` exited 0. The verifier used the production AWS SDK adapter plus a real `node packages/cli/bin/nomo.mjs replay` subprocess: roundtrip exit 0 restored exact bytes, printed an applied restore, appended signed reversal seq 2 and left 2 ledger entries; drift exit 1 preserved the human-changed bytes, printed `drift` and left only the original ledger entry. Thirteen HTTP requests reached the loopback fixture. This closes the local wire-protocol slice only; the release gate for an independent disposable S3-compatible service remains open because no such service is installed or provisioned.

## E6 PostgreSQL replay real-service wire verification (2026-11-27)

PostgreSQL legacy replay real-service wire proof is verified. `scripts/src/verify-postgres-replay-wire.mjs` runs only inside `disposable-postgres.mjs`, requires `NOMO_TEST_DATABASE_ISOLATED=1`, captures a persisted before-image through the connector API, executes the forward update, and invokes the real `node packages/cli/bin/nomo.mjs replay` subprocess with `NOMO_PG_URL`. Evidence: wrapper command exited 0. Roundtrip exit 0 restored `draft`, printed `applied: update-0-public.replay_wire_orders`, appended signed reversal seq 2 and left 2 ledger entries. Drift exit 1 preserved `human`, printed `column status changed`, and left only the original ledger entry. This closes the legacy persisted PostgreSQL replay slice against a disposable real service; it is separate from managed PostgreSQL recovery evidence and does not close production, cloud Neon, direct-versus-proxied transcript, or independent S3 service gates.

## E7 unified local real-service verifier (2026-11-27)

Unified local real-service verification is reproducible through `node scripts/src/verify-local-real-service.mjs`. The runner executes three sequential gates because disposable PostgreSQL owns fixed loopback ports: cloud integration on disposable PostgreSQL, legacy PostgreSQL replay on disposable PostgreSQL, and S3 loopback wire replay. Evidence: one fresh run exited 0 with PASS cloud integration (19084 ms), PASS legacy PostgreSQL replay (2501 ms), PASS S3 loopback wire replay (1498 ms), and final `PASS local real-service verification: 3/3 steps completed`. This command is local release evidence only: it does not prove production services, cloud Neon, independent S3-compatible storage, direct-versus-proxied transcripts, or the R3 hold path.

## E8 proxy transcript and held-dispatch verification (2026-11-27)

Proxy transcript and held-dispatch proof is verified for the generic MCP fixture. `scripts/src/verify-proxy-transcripts.mjs` spawns the fixture upstream directly and through the real `nomo-proxy` subprocess. Evidence: direct and proxied `tools/list` results are deep-equal, direct and proxied echo results are deep-equal, initialize protocol versions match at `2025-06-18`, the approved `orders_delete` hold reached upstream exactly once, and after the second hold expired the upstream delete-call count remained 1 with client result `expired`. Ledger decisions include `hold:approved` and `hold:expired`. The fixture logs upstream dispatch through an explicit argv log path because the proxy correctly strips unallowlisted environment variables from upstreams. This closes the local generic transcript/R3 no-write-before-release slice only; it does not yet prove service-specific Postgres or S3 proxied transcripts, human identity, or independent S3-compatible storage.

## E9 service-specific proxy and installable artifact audit (2026-11-27)

E9 audit baseline: service-specific proxy binding exists but is not wired into the standalone proxy binary. `legacyBindingRoot` explicitly supports only `postgres.row.update`, `postgres.row.delete` and `aws.s3.object.delete`; SDK/tests compose it, and it requires host capture, manifest, signed ledger, workspace and a provider-specific completion predicate. `packages/proxy/bin/nomo-proxy.mjs` currently passes no `legacyBinding` to `runProxy`, so the standalone MCP proxy still cannot honestly claim connector-backed Postgres/S3 capture even though the composition root exists. Installable-artifact infrastructure also exists (`scripts/src/bundle-cli.mjs`, `bundle-cli.test.mjs`, `release-packaging.test.mjs`), but the release document still limits clean offline packing evidence to `packages/verifier`; CLI remains private with `bin` pointed at `dist/nomo.mjs`, and blocker 3 requires a compiled/bundled distribution plus clean external install evidence. Next honest slices are separate: wire or explicitly refuse service-specific binding in the standalone proxy, and audit whether the existing CLI bundle already satisfies the compiled artifact contract.


## E10 standalone unbound service-binding refusal (2026-11-27)

Standalone `nomo-proxy` now explicitly refuses connector-recoverable tools it cannot bind: `postgres.row.update`, `postgres.row.delete` and `aws.s3.object.delete` fail closed when no durable `legacyBinding` resolves. The refusal happens before upstream dispatch, returns the concrete reason `host has no durable connector binding for <tool>; upstream was not called`, and records `allow:capture-failed` (or the matching hold capture failure) in the signed ledger. Embedded `runProxy` hosts keep the previous envelope-only default unless they opt into `refuseUnboundLegacyBindings`; observe posture still never resolves a recovery binding. Evidence: `pnpm --filter @nomo/proxy typecheck` exit 0; `node --test packages/proxy/src/bin.test.ts` 36/36 pass; direct real-binary witness exited 0 and returned JSON-RPC denial for `aws.s3.object.delete` with zero upstream dispatch plus ledger seq 1 `allow` and seq 2 `allow:capture-failed`; `git diff --check` exit 0; `node scripts/src/work-graph-check.mjs` reported `duplicate ids 0 / dangling deps 0 / done without evidence 0`. This closes the explicit-refusal slice only; it does not wire real Postgres/S3 connector capture into the standalone proxy and does not audit the CLI compiled artifact contract.



## E11 CLI compiled artifact audit (2026-11-27)

CLI compiled-artifact audit: the repository already has a real Rollup bundle builder in `scripts/src/bundle-cli.mjs`; it emits executable chunks plus `provider-manifest.json` and 56 licensed TUI icon variants, clears stale output first and fails on an unreplaced version placeholder. `scripts/src/bundle-cli.test.mjs` builds the artifact fresh rather than trusting a stale file. `scripts/src/release-packaging.test.mjs` also contains a CLI fresh-cache install integration with `--version` and an installed-TUI launcher proof, but that integration is explicitly gated behind `NOMO_NETWORK_PACKAGING_TEST=1` because it uses the npm registry/cache path. Evidence: `node --test scripts/src/bundle-cli.test.mjs scripts/src/release-packaging.test.mjs` exited 0 with 45 tests, 44 pass, 0 fail and 1 skipped; the skipped test was `packages/cli fresh-cache install integration runs` with the reason `Set NOMO_NETWORK_PACKAGING_TEST=1 for the npm registry integration`. Offline clean-install evidence remains limited to `packages/verifier`; `packages/cli` is still private and the network packaging integration was not authorized/run. Verdict: the bundle mechanism exists and is locally test-covered, but the compiled CLI artifact contract is not closed until the gated fresh-cache install evidence is run and the owner decides publication/privacy scope.



## E12 shared connector legacy-binding composition (2026-11-27)

The SDK now exports `connectorLegacyBinding`, the shared production composition that turns the existing connector registry into the proxy's durable legacy resolver for all three supported tools: `postgres.row.update`, `postgres.row.delete` and `aws.s3.object.delete`. It routes each bound call to the Postgres or S3 connector capture, writes the connector snapshot reference through the real `manifestWriter`, reuses the host's signed ledger append, and keeps the conservative completion rule (`result.applied === true`) unless the host supplies a stricter provider-specific predicate. Unsupported tools remain unbound. Evidence: `pnpm --filter @nomo/sdk typecheck` exit 0; focused connector-binding test 1/1 pass; full SDK tests 19/19 pass; `git diff --check` exit 0. Honest limit: this is the reusable host wiring primitive, not yet a live standalone-proxy or Workbench deployment. Those hosts still need explicit executor/snapshot/ledger lifecycle wiring; standalone `nomo-proxy` therefore still refuses unbound service-specific tools as implemented in E10.



## E13 SDK host connector-binding wiring (2026-11-27)

`NomoClient` can now compose a connector-backed legacy binding through the new `connectorBinding` option. The client creates one JSONL ledger store for the run, passes that same store into `runProxy`, and gives `connectorLegacyBinding` an append path through the identical append queue. This removes the cross-store chain-order race that two independent `jsonlStore` instances could have created. `runProxy` now accepts an optional precomposed `ledgerStore` for this embedded-host case; existing callers that omit it keep the previous behavior. `legacyBinding` and `connectorBinding` are mutually exclusive. Evidence: `pnpm --filter @nomo/proxy typecheck` exit 0; `pnpm --filter @nomo/sdk typecheck` exit 0; client plus connector-binding tests 19/19 pass including the end-to-end host test; proxy bin tests 36/36 pass; `git diff --check` exit 0. The end-to-end host test proves capture reaches the supplied Postgres connector and the resulting ledger verifies with `execute:dispatched` and `execute:completed`. Honest limit: the host still owns real Postgres/S3 executor construction and lifecycle, and no production Workbench or standalone-proxy deployment has been switched over yet.


## Rules that are not negotiable

- No push, merge, deploy, hosted CI, dependency install, or provider-costing call unless the user explicitly asks in the current task. (This push was explicitly authorized by the user on 2026-11-25.)
- Never print, copy, or persist a secret. Provider credentials live in the user's local OpenCode config; cloud sessions must not invent or embed them.
- Do not weaken tests, delete assertions, or add suppressions to reach green.
- One writer per file; preserve unrelated dirty changes; nomo-web is a protected submodule.
- Do not re-introduce the autonomous loop (launchd autoloop) - it was deliberately removed on 2026-11-25.
- Do not replace the hand-rendered TUI with a component-library skeleton. The documented decision (docs/DECISIONS.md) is not-adopted unless byte-for-byte parity is proven first.
- Verify with the narrowest meaningful command first, then typecheck, then the wider suite. Quote observed output in the graph before marking a node done.

## Honest limits a cloud session must know

- The harness is not itself an RL trainer. A separate offline MLX LoRA policy-gradient pilot now runs on the local Mac for synthetic binary decisions. It does not execute tools. H17 remains blocked on independent human-labelled preference data and held-out validation; keep the resulting adapter inactive.
- Fleet-wide revocation does not exist; only local single-process agent revoke. `docs/CONTEXT.md` names the registry, node inventory, acknowledgement, fail-closed disconnected-node and reconciliation requirements.
- GUI plans exist but are undecided (v1 vs post-v1) - do not build GUI work without a user decision.
- The vault memory in docs/memory/ is a snapshot from 2026-11-25; it does not update itself.

## 2026-11-28 proxy, SDK and connector-binding code review

Reviewed `72d40353..b9309db5` across the standalone proxy, proxy forwarding and legacy-binding root, SDK client and composition, connector registry, manifest and snapshot lifecycle, and the shared JSONL ledger. The current review changes are local to the proxy and SDK; `nomo-web` was not opened or changed.

### Findings and fixes

1. **P2 bug, observe mode refused unbound service tools.** The E10 refusal in `packages/proxy/src/bin.ts:848-855` applied in observe posture, despite observe forwarding policy denials. Refusal is now limited to fail-closed. Regression: `packages/proxy/src/bin.test.ts:369-380` proves a denied service tool is forwarded in observe mode.
2. **P2 bug, an injected ledger store did not satisfy fail-closed startup.** The guard at `packages/proxy/src/bin.ts:194-202` required `ledgerDir` even when `ledgerStore` was present. It now accepts either. Test at `packages/proxy/src/bin.test.ts:382-418` verifies the refusal is durably signed and the chain verifies.
3. **P2 bug, invalid capture evidence could enter the recovery manifest.** `packages/proxy/src/legacy-root.ts:161-185` used to write the manifest before the caller validated evidence. The root now validates the constructed evidence before persistence; `packages/proxy/src/legacy-root.test.ts:139-158` proves a digest mismatch leaves the manifest empty.
4. **P2 bug, cancellation could strand `execute:dispatched`.** A cancellation or pre-dispatch guard failure during the asynchronous dispatch-ledger append could prevent upstream send after the marker had been written, with no terminal outcome. `packages/proxy/src/bin.ts:320-352` now checks before writing the marker and records a validated failed outcome if the post-append check blocks dispatch. `packages/proxy/src/bin.test.ts:1142-1234` deterministically cancels during the append and verifies signed JSONL order `execute:dispatched` → `execute:failed`, valid chain, no upstream call.
5. **P2 test gap, refusal lacked signed-ledger verification.** Added with finding 2: the regression verifies `allow`, `allow:capture-failed`, zero upstream calls and `store.verify()` success.
6. **P3 test gap, delete-tool binding tests only checked resolution.** `packages/sdk/src/connector-binding.test.ts:78-130` now runs capture, manifest, dispatch and completed-outcome assertions for Postgres delete and S3 delete, alongside update.
7. **P3 documentation mismatch, SDK described an unbound fail-closed refusal.** `packages/sdk/src/client.ts:45-50` now states the embedded client's actual envelope-capture and forwarding behavior.
8. **P3 documentation mismatch, capture-gate JSDoc promised a nullable result.** `packages/proxy/src/forward/tools.ts:334-342` now documents the discriminated result.

### Accepted risks and boundary review

- **P1 data-loss risk, fixed in the P04.04 follow-up:** `jsonlStore()` originally kept its append queue per store instance, so two instances in one Node module could read one tail and append duplicate sequence numbers. The queue now lives at module scope keyed by resolved file path; `store-group-commit.test.ts` verifies the chain across two stores. Separate worker isolates and processes remain unsupported and require Postgres (`packages/ledger/README.md`).
- **False alarm / accepted risk:** SDK connector composition imports internal source-level types from sibling packages (`packages/sdk/src/connector-binding.ts:1-8`). These workspaces are private and the repository uses this source-level monorepo convention; there is no published package contract to repair locally. Publication/export scope remains an owner gate.
- Manifest writes use an exclusive filesystem lock and atomic replacement; local snapshot retention and concurrent protected admissions have dedicated tests. Connector capture and recovery tests exercise Postgres and S3 lifecycle, restart, digest verification, and refusals. Package boundaries and injected executor lifetime remain host-owned as documented.

### Verification

- `pnpm --filter @nomo/proxy typecheck`, exit 0.
- `pnpm --filter @nomo/sdk typecheck`, exit 0.
- `pnpm --filter @nomo/proxy test`, 186 tests, 186 pass, 0 fail.
- `pnpm --filter @nomo/sdk test`, 20 tests, 20 pass, 0 fail.
- `pnpm --filter @nomo/connectors test`, 428 tests, 426 pass, 0 fail, 2 skipped.
- Focused cancellation regression, 1/1 pass; focused proxy binding tests, 51/51 pass; SDK client and connector-binding tests, 19/19 pass.
- `git diff --check`, exit 0; `node scripts/src/work-graph-check.mjs`, `duplicate ids 0 / dangling deps 0 / done without evidence 0`.
- No commit, push, deploy, publication, dependency installation or network packaging was performed.

## 2026-11-28 E15 proxy dispatch checks and fallback refusal

- **P2 bug.** The E14 change invoked `beforeToolDispatch` twice for a bound call. The local bridge consumes its per-call guard on invocation, so the early check could leave the final send without a current per-call check. `packages/proxy/src/bin.ts:318-352` now invokes the host check once after the signed dispatch marker and directly before upstream send. An already-cancelled call stops before dispatch. Cancellation during the append still records a signed failed outcome.
- **P2 bug.** A configured `legacyCapture` took precedence over `refuseUnboundLegacyBindings`. `packages/proxy/src/bin.ts:844-863` now refuses the unbound service tool in fail-closed mode before invoking fallback capture. The signed refusal and observe forwarding remain covered.

Both regression assertions failed before the fix. The focused proxy command `pnpm --filter @nomo/proxy exec node --test --test-name-pattern='precomposed ledger records|bound legacy call records capture|cancellation during dispatch evidence|observe posture forwards unbound service' src/bin.test.ts` passed 4/4 after the fix. Both package typechecks exited 0. Full `pnpm --filter @nomo/proxy test` passed 186/186 and `pnpm --filter @nomo/sdk test` passed 20/20. `git diff --check` and `node scripts/src/work-graph-check.mjs` exited 0.

## 2026-11-28 H16 isolated real inference and corpus intake

The operator opted into new runs with synthetic, non-private tasks in an isolated workspace. An ephemeral Swift adapter called the on-device Apple Foundation Model through the Workbench provider seam. The real `run-eval` path ran four cases with independent exact-answer shell verifiers and signed rewards. The new corpus intake authenticated and froze two train and two held-out measurements. All four passed. The measured run produced corpus digest `sha256:4bea909ce5a2dd581092b3d7e20eed3198193ed1c1cf4b84177ab572b9a4cb8e`. End-to-end time was 476-4,255 ms per case. The adapter, including startup and inference, accounted for 6,052 of 6,384 ms across the four cases. This sample does not compare runtimes or languages.

This is a pipeline pilot on easy tasks. There is no gain estimate, human preference dataset, reward-model validation or model update. The signed ledger was verified during the pilot and the disposable workspace was removed. Technical and language choices are documented in `docs/HARNESS-LEARNING.md`. Use TypeScript for orchestration, Python with MLX for a small Apple silicon fine-tuning pilot and PyTorch/TRL for accelerator training. Keep scope and model activation under the existing operator approval contract.

## 2026-11-28 G1 local gradient RL pilot

Qwen2.5-0.5B-Instruct at 7ae557604adf67be50417f59c2c2f167def9a775 ran offline in MLX 0.32.5 and MLX-LM 0.32.2. Two runs each completed 24 LoRA policy-gradient updates over 384 sampled binary decisions with 273 exact training rewards. Held-out accuracy was 16/16 before and after, false A stayed zero, and mean probability for the correct action was 0.564696 before and 0.918382 after. Training took 9.767 s and 8.979 s, with peak MLX allocation 2.49 GB. Checkpoint reload matched the metrics. Both runs produced SHA-256 1d0ea476a73e8e61b1c5bfbedf6c8d1c677431ac53bb0771c4b873e23bf30d39. The task template was shared across disjoint training and held-out IDs. No model was activated.

Integrated local proxy, connector and final E2E scripts exited 0 after replacing a stale source-text assertion with the live fail-closed startup check. E2E wrapper tests passed 7/7. Independent S3, clean distribution, Rust TUI release integration and reviewed human preferences remain separate gates.

Post-training cross-template diagnostic used 12 synthetic cases absent from training. Base and adapter were both 9/12, each with two incorrect A choices. Mean probability of the correct action was 0.6191 before and 0.7386 after. This rules out a claim of better decision accuracy and disqualifies the adapter from an operational authority gate.

## 2026-11-28 G2 persistent Qwen3.5 MLX runtime and NOMO harness

The selected `mlx-community/Qwen3.5-0.8B-8bit` checkpoint is pinned at revision `87e768fbfa03994095f3d14527c80c5ae70c5758`, Apache-2.0, SHA-256 `9a887c5731520e33bbd324378ecb7b560c1f750af16a6dc28229d500304e656c`. The model is in `~/Library/Application Support/NOMO/models/Qwen3.5-0.8B-8bit`, with an isolated Python 3.14.3 arm64 runtime at `~/Library/Application Support/NOMO/venvs/qwen35-mlx-vlm` (mlx-vlm 0.3.12, MLX 0.32.5, MLX-LM 0.32.2, Transformers 5.24.1, PyTorch 2.15.0, torchvision 0.29.2). The offline launcher is `~/Library/Application Support/NOMO/bin/qwen35`; no PATH or shell profile was edited. Text smoke test returned `A`; a temporary synthetic green-square image test returned `green`.

The diverse synthetic LoRA run completed 24 updates/384 rollouts (355 rewards) in 49.125 s, peak MLX allocation 2.317 GB. The trainer's fixed-template holdout improved from 12/16 to 16/16. Fresh NOMO `run-eval` comparison through an isolated fixture signed and froze eight exact-answer cases: base 4/8 (3/6 held out), diverse adapter 6/8 (5/6 held out). Corpus digests: base `sha256:a8e748c702e6071b6ecdfd0cb70db01d587aec2e816a14881fb4b03eb3e293f1`; adapter `sha256:95a2eca7c4dd007063083875ce5f2225b7476c270971a6b5982c439f21df1d1b`. Diverse adapter SHA-256 `90c81758a56a5ce68436b044206df5e2ede44e196b91b1f41bd24542de4942ad`.

An earlier legacy-template adapter scored 7/12 on its separate cross-template challenge versus 11/12 for the base and raised false-`A` errors from one to five. The pilot is synthetic and small; no adapter is activated. H17 remains blocked only on independent human preference labels and representative human-labelled held-out validation. Commands and metrics are in `docs/HARNESS-LEARNING.md`; local reports are saved under the model's `runs/` directory.

## 2026-11-28 G3 Qwen3.5 local Workbench endpoint

Added `scripts/src/qwen35-server.sh` and installed a mode-700 copy at
`~/Library/Application Support/NOMO/bin/qwen35-server`. It serves the pinned
base model offline at `http://127.0.0.1:8080/v1`, binds explicitly to
loopback, and disables browser CORS by passing an empty allowed-origin list.
Optional LoRA selection uses `NOMO_QWEN35_ADAPTER=<run-directory-name>`; names
are restricted to one path component, symlinks resolving outside the model's
`runs/` directory are refused, and the adapter files must exist. Base remains
the default. MLX's server warns it is for development and has no client auth;
other local processes can still call the loopback service.

Verification: shell syntax passed; invalid port, traversal name and symlink
escape were refused. `/v1/models` and `/v1/chat/completions` returned 200, a
hostile Origin got no `Access-Control-Allow-Origin`, and `lsof` showed only
`127.0.0.1:18080`. Real Workbench `configure`/`start`/`settled` runs passed for
the base and explicitly selected diverse LoRA adapter. Both temporary
workspaces were deleted; sessions settled `idle`, produced `READYREADY`, and
had no provider tool-call events under `NOMO_PERMISSION_MODE=plan`. The actual
user Workbench provider profile was not changed. The first adapter validation
exposed an unquoted Python path containing `Application Support`; the launcher
was fixed and the security probes then passed. Both test servers were stopped.
`pnpm --filter @nomo/workbench typecheck` exited 0 and focused provider
catalog/stream tests passed 39/39. `git diff --check` and the work-graph
structure check exited 0.

For manual use, start the server, then connect NOMO Provider settings to
`http://127.0.0.1:8080/v1` as Custom API / Chat Completions with placeholder key
`local-only`, and choose the model in the validated catalog. That UI save
changes the active provider profile. Full commands and limitations are in
`docs/HARNESS-LEARNING.md`.

G3 is complete for local transport only. It does not certify the UI flow,
remote serving or model quality. H17 still blocks weight activation until
independent human preference annotations and a representative human-labelled
held-out set are supplied and reviewed. No model was activated; no push,
deployment, network packaging or protected submodule access occurred.

## 2026-11-28 G4 Qwen3.5 Control Plane provider setup

Started the local Qwen endpoint and Control Plane on ephemeral loopback ports,
with a fresh temporary Workbench data directory and `NOMO_PERMISSION_MODE=plan`.
The same `POST /api/provider` contract used by Provider settings returned HTTP
200, `connected: true` and one validated local model. A subsequent `GET`
returned HTTP 200 with the expected loopback URL and model catalog. The
temporary Workbench and both servers were shut down; the user's persistent
provider profile was not changed. This verifies the Control Plane API path,
not browser interaction. `docs/HARNESS-LEARNING.md` has the full local setup.
H17 remains blocked on independently supplied human preference and held-out
labels.

## 2026-11-28 P04.01 Companion API inventory

Completed a source-backed inventory in `docs/COMPANION-API-INVENTORY.md` and updated `docs/RELEASE-1.0.1-MATRIX.md`. It maps direct routes and all five envelope bindings to their authority checks, service functions and tests; desktop session/approval/recovery APIs remain explicitly outside device authority. The accepted read-only phone decision is preserved.

Review finding: direct LAN requests do not compose the two credentials. The Control Plane remote gate requires `NOMO_CONTROL_TOKEN`, the Apple client sends the device token, and the hosted gateway excludes `/api/companion/*` while forwarding only its host token. This fails closed and blocks a direct LAN release; it is not an auth bypass. P05.06 stays open pending a reviewed transport/auth design and real device round trip. No runtime behavior was changed. Added explicit negative gateway tests for the envelope and invitation endpoints.

Verification: companion route/envelope tests 32/32; shared fixture tests 7/7; beta auth tests 3/3; focused server auth tests 2/2; gateway test 1/1; proxy and SDK typechecks exit 0; `git diff --check` exit 0; work graph check reports duplicate ids 0 / dangling deps 0 / done without evidence 0. No push, deploy, publication, network packaging, dependency install or protected submodule access.

## 2026-11-28 P04.02 Companion protocol contract review

Reviewed the server binding catalog, shared fixture validator, and Apple `CompanionHTTPClient` response contract. Fixed three concrete issues while preserving the read-only phone decision:

- Unbound protocol operations returned an error without device/workspace identity, so the Swift client rejected the refusal as `identityMismatch`. The server now echoes only bounded caller claims for correlation; it does not authenticate them or dispatch the request. Regression tests prove `approval.decide` and `recovery.apply` are denied and have no operation receipt.
- Handshake validation incorrectly used the executor's current bindings as the v1 protocol catalog. Schema-known but unimplemented capabilities now return `unsupported`; bound capabilities stay `pending`. Duplicate requested capabilities are refused.
- Shared fixture validation rejected an error-only `approval.decide` refusal because it required a domain receipt. It now permits an error with no receipt and still rejects a bodyless denial without an error.

Verification: Control Plane tests 34/34; shared fixture tests 8/8; `pnpm exec tsc -p apps/control-plane/tsconfig.json` exit 0; proxy and SDK typechecks exit 0. `swift test --package-path apps/apple/CompanionProtocolKit` could not start tests: selected `/Library/Developer/CommandLineTools` lacks XCTest, and no Xcode app is installed. P04.02 is recorded blocked on that required Swift verification plus security review; no toolchain was installed. Phone approval/recovery remain unsupported.
Final checks after recording the terminal node: `git diff --check` exit 0; `node scripts/src/work-graph-check.mjs` reports duplicate ids 0 / dangling deps 0 / done without evidence 0.

## 2026-11-28 P04.03 Companion runtime-limit audit

Review findings, highest severity first: (1) **security issue, fixed**, the
server accepted envelope expiries longer than the advertised 900-second replay
window; it now refuses 900,001 ms while accepting 900,000 ms. (2) **data-loss
risk, fixed**, idempotency pruning evicted live keys after 500; the store now
keeps all live keys and refuses a new revoke/pair before any effect at
capacity. (3) **bug, fixed**, reads did not expire records at 24 hours; a key
is now new at the exact deadline. (4) **architecture/security boundary, open**
- device-count and idempotency read/effect/write are not atomic across separate
processes sharing `NOMO_DATA_DIR`; only same-invitation spend uses an exclusive
claim. (5) **test gap, open**, Swift XCTest cannot run under selected Command
Line Tools; Xcode is absent. Mutation/stream concurrency and grant/recovery
limits belong to still-unsupported capabilities and are not active controls.
Sources, line references, P04 limits, and remaining risks are in
`docs/COMPANION-API-INVENTORY.md`; P04.03 remains open.

Tests were written first and exposed the replay-window and idempotency-capacity
failures. Raw HTTP body tests cover exactly 65,536 and 65,537 bytes; shared
fixtures cover 32,000/32,001-character prompts, 1,000/1,001 events and
oversized event pages. Credential and invitation expiry, eight-device cap,
32-invitation cap, 500 idempotency records and retention boundary have focused
coverage. The per-event 32 KiB limit is unreachable for a valid event under the
stricter field bounds; the validator now keeps an explicit byte guard.

Verification: `pnpm --dir apps/control-plane test` passed 309/309; shared
fixture tests passed 8/8; Control Plane TypeScript compilation, proxy typecheck
and SDK typecheck exited 0. The first broad run exposed an unrelated stale test
expecting 20 harness-settings rows while the returned settings object had 28;
the test now compares rows to actual settings keys and the repeated package run
passed. `git diff --check` and graph integrity were rechecked after recording.
No dependencies were installed, and nothing was pushed, deployed or published.

Next: continue the separately approved local Qwen3.5-0.8B mathematics pilot
with the pinned public GSM8K train/test data. The first local inference attempt
did not produce a parseable answer within 512 tokens, including after one
prompt/sampling adjustment. Resolve this on train-derived validation data
before evaluating or training against the official test split.

## 2026-11-28 G5 GSM8K Qwen3.5 math pilot, blocked before training

Prepared the public OpenAI GSM8K data outside the repository, pinned to commit
`3101c7d5072418e28b9008a6636bde82a006892c` (MIT). Dataset hashes, conversion,
counts, and the inference blocker are recorded in `docs/HARNESS-LEARNING.md`;
the full data manifest and model files remain under the local model's `runs/`
directory. Conversion tests passed 4/4 and both new JavaScript/Python helpers
passed syntax checks.

The pinned base model loaded and its SHA-256 matched. Two thinking-mode smoke
generations reached the 512-token cap and returned no parseable numeric answer;
the second run followed one targeted prompt/sampling correction. Per the retry
limit, no baseline score, training run, signed NOMO reward corpus, or adapter
was produced. Base weights and existing adapters remain untouched. No package
was installed; the pre-existing MLX venv is 1.5 GB, model 985 MB, new data/run
4.7 MB, with 38 GB free. See the work graph node
`g5-qwen35-gsm8k-math-pilot` for command evidence and the stop condition.


2026-11-28: Math worker output limit raised to 2,048 tokens. One train-derived validation prompt measured 48.94 generation tokens/s, 265.95 prompt tokens/s, 42.282 s and 1.002 GB peak MLX allocation. Generation reached the limit without a final answer; training remains blocked. Model configuration lists 262,144 positions; that context length was not tested.

2026-11-28: Math worker limit raised to 8192 and Qwen card presence penalty 1.5 added. Same validation case: thinking 8192 tokens, 163.302 s, 50.47 tokens/s, peak MLX allocation 1.026 GB, truncated without answer. Separate non-thinking diagnostic: 5 tokens, 1.011 s, 52.72 tokens/s, answer 14 instead of 16. One case is not an accuracy benchmark. No training or activation. Model card states 262144 total context tokens; full length was not tested.


## 2026-11-28 G6 8-bit Qwen math speed comparison

Local MLX on 12 deterministic train-derived validation cases, 512-token cap: standard non-thinking 0/12 exact, 1 truncated, 789 ms mean, 84.93 mean per-request tokens/s; concise non-thinking 6/12, 1 truncated, 2960 ms, 72.99 tokens/s; thinking 0/12, 12 truncated, 7215 ms, 72.34 tokens/s. The selected concise non-thinking setting gave 6/24 strict-marker exact on a disjoint validation subset, 2 truncated, mean 2814 ms, 75.79 mean per-request tokens/s. All correct counts also have strict #### marker. Parser checks a marker-only line, not necessarily the last line; raw completions were not retained for re-scoring. Small development subsets are not an official GSM8K score. Reports and scripts are local under the model runs/gsm8k-math-20261128/speed-validation directory. Base 8-bit weight hash unchanged; no install, training, activation or held-out scoring. G5 remains blocked.


## 2026-11-28 G7 Qwen local math through NOMO run-eval

Six public train-derived GSM8K validation prompts ran through isolated Workbench and actual NOMO run-eval using the pinned 8-bit Qwen and a persistent offline MLX worker. Raw completions, references, signed ledger entries, settings, and public key are kept in owner-only local model run folders nomo-eval and nomo-eval-v2. First verifier scored 3/6; inspecting retained outputs exposed a false negative: correct `#### 22` at the end of a sentence was rejected. The local verifier now accepts a final whitespace-delimited marker and still refuses truncation, trailing material, malformed or wrong numeric answers. A second run scored 4/6; all six model responses were byte-identical. Two failures remain wrong answers. Signed corpora sha256:9cc52b08595244d0db9f79b9286f23bc034647512225741f7efdae062da75439 and sha256:64975526d33e404e81f3c824b31f9b5f435e21d221be95e2845d366998ee42e2 were reverified from the 12 retained ledgers and saved keys; those keys need independent pinning for an external trust anchor. Local verifier self-check passed; node --test scripts/src/harness-corpus-freeze.test.mjs scripts/src/harness-qwen35-math-data.test.mjs passed 5/5; git diff --check and work graph check passed. The corpus train/held-out labels are diagnostic partitions of train-derived validation; this small verifier-tuned set is not an unbiased score. No general shared harness or model weights were modified, no RL training or activation occurred. H17 remains blocked on human preference labels.


## 2026-11-28 G8 Local Qwen math adapter and self-service workflow

The Czech guide and offline scripts are under the local 8-bit model directory in `runs/math-pilot-tools`. They cover base inference, supervised QLoRA, standalone adapter inference, paired NOMO scoring and saved evidence verification. A batch of two exhausted the usable memory budget on this 16 GB Mac. Batch one with gradient checkpointing completed 60 steps over a deterministic pool of 1,024 train examples and produced a 3.4 MiB adapter with 62 finite tensors.

On 24 fresh train-derived GSM8K validation cases excluded from optimizer and loss validation data, the base scored 11/24 at 3.27 s and the adapter 4/24 at 1.69 s on average. Two cases improved and nine regressed. The diagnostic provider fixture preserves the actual finish reason for the gate, so truncated outputs score zero. Both corpora and all 52 signed records, including four training probes outside the comparison, were checked from the saved evidence. Five focused tests passed. Results are in `runs/math-lora-pilot-02/comparison.json`. The base is the preferred variant on this sample. G8 verifies supervised fine-tuning and evaluation. Learning from rewards and the independent H17 preferences remain separate work.


## 2026-11-28 P04.04 Companion client, transport, storage and ledger review

Two read-only reviews covered Apple client handling and Control Plane/transport
boundaries. The review fixed POSIX invitation directory exposure, recovery of a
lost revoke receipt, and the globally unscoped idempotency-key bug. The host
revoke route can repair a receipt after device revocation; the retired device
cannot retry its envelope. Pairing still has a crash window between spending an
invitation and persisting the device. Windows ACL confidentiality remains
unverified.

The standalone Control Plane previously allowed a valid host token with
`NOMO_CONTROL_HOST=0.0.0.0`, sending bearer-authenticated traffic over plain
HTTP. It now binds only to `127.0.0.1` or `::1`; remote access must terminate
TLS in a gateway. A separate review found that two `jsonlStore()` instances
could read one tail and append duplicate sequence numbers. Their append queue
now shares module-level per-file state; the deterministic test reproduced the
fork before the fix and verifies the signed chain after it. Cross-process and
separate worker-isolate sharing remain unsupported.

The Apple client now binds successful pairing receipts to their envelope
device/workspace, redacts direct `Mirror` access to the credential, validates
Keychain-decoded credentials, deletes corrupt Keychain bytes before reporting
empty, rejects URL userinfo/query/fragment and non-envelope paths, refuses HTTP
redirects, and checks handshake executor/key identity. The event page model
still cannot bind its declared scope to the credential scope; no production
event-page caller exists yet. Apple source builds and test sources parse, but
XCTest is unavailable under the selected Command Line Tools, and no physical
device or real URLSession redirect result is claimed. Full findings and source
references are in `docs/COMPANION-API-INVENTORY.md`.

Verification: focused Companion tests 41/41; full Control Plane package
313/313; Control Plane TypeScript compile exit 0; ledger 155/155 and typecheck
exit 0; proxy 186/186 and typecheck exit 0; SDK 20/20 and typecheck exit 0;
Apple package build succeeded; edited Swift tests parsed. `swift test` remains
blocked because XCTest is unavailable. Final diff and work-graph checks are
recorded in `.nomo/work-state.json`. No push, deploy, dependency install,
network packaging or protected submodule access.

## 2026-11-30 Git consolidation onto main (omp session, user-directed)

The user directed that all further work happens only on `main`. Observed and
verified git facts:

- `main` was a strict ancestor of `tui-merge-main` (`git merge-base
  --is-ancestor` observed), so the consolidation was a pure fast-forward:
  `git update-ref refs/heads/main tui-merge-main` moved main from `c6beb23c`
  to `b9309db5` with no merge commit and no content change.
- The primary checkout switched to `main`; all 59 uncommitted companion,
  packaging and ledger files were preserved bit-for-bit (git carried them
  because both branches resolved to the same tree).
- `tui-merge-main` still points at `b9309db5` and is kept as a reference;
  nothing was deleted.
- The month-old stale worktree `.worktrees/main-current` (branch `main`,
  414 commits behind, dirty since 2026-10-30) was archived before removal:
  full diff saved to `.nomo/archive/main-current-dirty-2026-10-30.patch`
  (3,556 lines) and stashed as `stash@{0}`. A subagent analysis verified all
  14 files against the committed tree: vim mode, key remapping, image input,
  Ctrl+C quit-confirm and the settings tab were all deliberately redesigned
  or rejected in the completed TUI work; only model roles (~110 lines) and a
  redacted preview-first `/share` export (~70 lines) have no committed
  equivalent and remain as product-scope decisions, fully preserved in the
  archived patch. Nothing was ported because nothing needed porting.
- Nothing was pushed, published or deployed. Local `main` is 63 commits
  ahead of `origin/main`; `origin/main` (`72d40353`) is a strict ancestor,
  so a push would be a fast-forward, but push requires explicit user
  direction.

The TypeScript TUI upgrade track itself was already complete before this
session. This session re-verified the gate on `main` and an independent
read-only audit (swe-2-1) confirmed every documented completion claim is real
wired source, not orphaned code or stale documentation:

- `pnpm run test:tui` on main: exit 0; Node tests 566 pass / 0 fail / 0
  skipped in 39.9 s; 120 visual snapshot hashes match committed frames; PTY
  matrix PASS for every scenario at 40x12, 80x24, 120x40, 160x45 and 200x48
  including terminal restore under SIGTERM/SIGINT/SIGHUP/fatal/exit,
  bracketed paste, mouse and double Ctrl+D exit.
- Perf facts from the same run: 200x48 p50 2.40 ms p95 3.21 ms over 12,799
  transcript rows; 80x24 p50 1.91 ms p95 2.32 ms over 14,399 rows; row
  scaling exactly 2.00x with paired median time 1.95x.
- `pnpm --filter @nomo/cli typecheck` exit 0; `@nomo/workbench` exit 0.
- Audit verdict: all 10 load-bearing claims verified-wired (chat-markdown,
  minimap + mouse navigation, run-activity redaction ownership, OSC52
  fallback, palette fuzzy/aliases/frecency/preview, T13-T18 panels, sticky
  breadcrumb, NOMO_TUI_KEYBINDINGS, zero orphaned modules except the
  deliberate `tui:preview` leaf, zero incomplete-work markers).
- A second read-only inventory of all 59 uncommitted files verified the
  dirty tree is coherent complete work matching its graph nodes' evidence;
  the only remaining gates are external (Xcode toolchain for Swift XCTest,
  owner push/publish decision, physical-device evidence, a viable GSM8K
  inference route). The tree is safe to keep indefinitely as-is.

Task graph node `m1-main-consolidation` records the exact evidence.

## 2026-11-30 R-series production Rust wiring landed (omp session, user-directed)

The R-series proof-of-concept chain is now production wiring on `main`, per the
protocol boundary plan's strangler pattern:

- **rs1 transport server** `packages/workbench/src/tui-transport-server.ts` ,
  executes validated R0 intents against a real Workbench over one stdio pipe
  pair; event-driven only, completeness-proving incremental transcript
  streaming with full-snapshot fallback on any doubt. 9/9 tests, typecheck exit 0.
- **rs2 Rust client** `packages/tui-rs/`, new crate (`nomo-tui`); protocol over
  stdin/stdout, terminal through `/dev/tty` (crossterm use-dev-tty). cargo test
  29/29, build exit 0. Honest limits: no markdown/panels/minimap/palette;
  transcript capped at the newest 100 rows (no paging intent exists in R0).
- **rs3 CLI wiring** `nomo tui --frontend rust`, experimental; TS-only flags
  are refused rather than silently dropped; `NOMO_TUI_RS_BIN` override, else
  `packages/tui-rs/target/{debug,release}/nomo-tui`.
- **rs4 PTY proof**, a scripted composer typed "hello integration test" through
  the full chain; the provider answered in Czech and the transcript painted;
  alternate screen entered and restored; exit 0.
- **Workbench repair found by rs4**: legacy snapshots restore missing
  `continuationCount`/`runTokenCount` as `undefined`, which the protocol
  validator rejects. The restore path now normalizes them to the honest floor 0.

## 2026-11-30 U8 model roles and redacted /share (omp session)

The two product ideas archived with no committed equivalent are now wired:

- Model roles (version 1): operator-named labels pointing at catalog model IDs,
  validated fail-closed on load, persisted in the encrypted snapshot, at most 32
  roles. TUI: `/role`, `/role set NAME MODEL-ID`, `/role remove NAME`,
  `/model role NAME`; Models rows carry `roles …` badges; availability is
  checked against the connected catalog and shown honestly.
- `/share`: preview-first redacted local-only export of the selected
  conversation, timestamps, roles, redacted text, first 6 events, never
  payloads/IDs/provider settings/usage/decision tokens; 0600, never overwrites;
  explicit confirmation before anything is written.
- Verification: both typechecks exit 0; caller tests 128+9+131+18 pass; visual
  snapshots re-accepted for the five help frames after visual review (77
  commands now); end-to-end smoke observed role set/refusal/persistence and
  share redaction (fixture secret absent, [redacted] present).

## 2026-11-30 G5A GSM8K inference route established (omp session)

The g5 resume condition is met. Model weights re-verified against the pinned
SHA-256 before the provenance file was reconstructed; GSM8K re-pinned at commit
3101c7d… (train 7090 / valid 383 / held-out 1319, disjoint). Route attempts on
24 deterministic validation cases (non-thinking, 512 cap, seed 42): concise
zero-shot 0/24, fewshot-1 4/24, **fewshot4 6/24 strict exact, zero truncation ,
selected**, fewshot4stop 3/24. Failures are genuine 0.8B capability limits, not
route failures. Raw completions retained owner-only under
`runs/gsm8k-math-20261130/route-baseline/`. No training ran; base unchanged.

## 2026-11-30 Rust client extension waves r7-r10 (omp session, user-directed)

User chose to extend the Rust client gradually. Landed since rs1-rs4:

- **r7 transcript paging protocol**, `transcript.page` intent +
  `transcript.paged` event close the missing paging vocabulary the rs1 review
  recorded. Production smoke: consecutive pages do not overlap, hasMore truthful.
- **r8 client paging/composer/picker**, scrollback paging with single-in-flight
  discipline, transcript cap 2000, composer word-movement/Ctrl+K/in-memory
  history, session picker panel. 43 cargo tests, PTY-verified through production.
- **r9 approvals panel/footer/help**, per-hold decision targeting with reason
  flow (Enter approve-with-reason, Ctrl+D deny-with-reason in the reason line),
  one-row footer strip, drift-proof help generated from the key catalog.
  55 cargo tests, PTY-verified.
- **Wire contract tightening**, prompt-derived session titles no longer cross
  static metadata (adoption gate: prompt content is transcript-only). The
  contract test asserts title absence; rust client labels degrade to ids until
  r10's transcript-derived labels land.
- **r10 in flight**, hand-rolled markdown subset for assistant rows +
  transcript-derived session labels.

GSM8K LoRA training in progress (resumed from the iter-200 checkpoint after an
external interruption; loss curve shows overfitting onset after iter ~100, so
the final measurement compares multiple checkpoints, not just the final adapter).

## 2026-11-30 G5B verdict: adapters stay inactive

The user-directed GSM8K LoRA measurement is complete. Base 6/24 strict exact
vs adapter-iter100 2/24 vs adapter-final 5/24 (2 truncated) on the same 24
validation cases. Format trained perfectly (`####` everywhere) but arithmetic
regressed, the binding constraint is 0.8B capability, confirmed. All adapters
inactive; base fewshot4 route stands. Full analysis in docs/HARNESS-LEARNING.md.

## 2026-11-30 evening: wire surfaces extended (omp session)

r14 project access over the wire: offer carries display-safe metadata only,
exactly-once `project.decide` intent, offer-change forces full snapshot
republish, client confirmation panel mirrors the TS decision copy. PTY-proven
end-to-end with a real `--project` flag through the CLI. `--session`,
`--project` and `--skill` now work with `--frontend rust`; `--import-provider`
and `--once` remain refused.

r11/r13 client robustness: slash interception (no slash text reaches the
model), Ctrl+P palette over wire metadata, panic-safe restore with visible
panic reporting, transcript search, mouse wheel. cargo test 95/95.

r15 server side: wire `modelCatalog`, attached provider carries models, idle
providers are zero-cost rows. Production smoke verified 4 providers/83 models.

PTY matrix note: one Undo-scenario crash appeared mid-afternoon while the
LoRA training run held most of the machine's memory; 12/12 targeted repro
passes after the training ended and the full matrix passes all sizes. Treated
as environmental, not a TUI defect; worth re-running the full matrix before
any release claim made under memory pressure.

## r15 model picker landed

cargo test 103/103. PTY-verified on the production chain: picker groups models
under the attached provider, navigation skips unattached rows, /model
validates exact ids. Selection forwards only into session.create, mirroring
the TS /model new-conversation semantics. Remaining rendering gaps: markdown
tables and blockquotes (r16 in flight), the minimap, mouse hit-testing.
Deferred wire surfaces, each a strangler wave of its own: ledger panel,
documents/diff, usage history, settings, reconnect/backpressure policy,
--import-provider (host subscription import is deep workbench machinery; not
TUI completion), --once (snapshot mode is TS-only by design).

## 2026-11-30 late evening: rendering parity closed (omp session)

r16 markdown tables+quotes and r17 minimap close the last documented rendering
gaps in the Rust client. cargo test 125/125. The strangler migration state:
the Rust client is a feature-coherent chat surface, streaming, paging,
composer, sessions, approvals, project access, palette, search, models,
minimap, mouse, verified end-to-end through the production chain in repeated
PTY proofs. Remaining gaps are wire surfaces, not rendering: ledger,
documents/diff, usage-history and settings panels each need their own
server-side projection; reconnect/backpressure policy unwritten;
--import-provider and --once stay TS-only. The TypeScript TUI remains the
full operator surface and canonical reference; the PTY matrix passes all
scenarios at all sizes.

## Final verification 2026-11-30 night (omp session close)

Full PTY matrix after all waves: PASS every scenario at every size (54 PASS,
0 FAIL). All typechecks green, transport server tests 9/9, CLI tests green,
graph-check clean. The session closes with every active node done; remaining
open items are the two externally blocked nodes (h17 human-labelled data,
rfs-p04-02 Xcode toolchain) and the deferred wire surfaces documented in
docs/plans/2026-11-26-tui-protocol-boundary.md R23.

## State after the Rust TUI migration completion (2026-12-02, omp session)

**The strangler migration waves r18-r32 are complete.** The Rust client in
`packages/tui-rs` is feature-complete against every TS TUI operator surface
except surfaces deliberately documented as non-goals in
`docs/plans/2026-11-26-tui-protocol-boundary.md` (R32-R36 decision records):
clipboard copy (native mouse selection covers it), provider administration
(CLI-level permanently), session rename/delete (no such wire or TS surface
exists), client auto-reconnect (impossible by architecture, the transport
server is a stdio layer over an in-process workbench; its death means the
session state died with it).

### Verified end state at HEAD `7d33a38e0b`

- `cd packages/tui-rs && cargo test --offline`: **209/209**
- `node --test packages/workbench/src/tui-transport-server.test.ts`: **61/61**
- `bash scripts/rust-tui-pty/final_battery.sh`: **15/15 drivers PASS**, the
  migration's parity proof artifact, now honestly gating (any transport,
  graph, or diff-check failure fails the sweep)
- `cargo fmt --check` / `cargo check --locked`: exit 0
- `pnpm exec tsc -p packages/{cli,workbench}/tsconfig.json`: exit 0 **at HEAD**
- Graph: 224 nodes, 221 done, 2 blocked, 1 cancelled

### Security closeouts this migration absorbed

F1 wire input cap (inbound flood bound), F2 idempotency payload binding
(reused key for a different mutation rejects), F3/F4 availability review,
plus the final mutation-window closeout: in-flight joins in
`session.export`, `workspace.recovery-apply` and `workspace.document-edit`
eliminate the concurrent same-key double-mutation case (payload identity
recorded before the first await; matching concurrent payloads join the one
execution). UTF-8 boundary-safety throughout: render-path truncations cannot
panic on multi-byte content; the transport input path decodes pipe chunks
through StringDecoder so split multi-byte characters cannot corrupt operator
text before JSON parsing.

### Deliberately open (human gates, not work items)

- **Default `--frontend rust` flip**: human product decision per R32. Until
  then `nomo tui` defaults to TS; the Rust client runs via `--frontend rust`.
- **h17-human-validated-reward-model**: blocked until independently
  human-labelled data is supplied; synthetic substitution is explicitly
  forbidden by its stop condition.
- **rfs-p04-02-readonly-mutation-contract**: TS verifiers green (envelope
  16/16, fixtures 8/8), implementation committed in `ab57acc7`. Blocked
  solely on `swift test`, XCTest does not exist in this environment without
  a full Xcode install. Re-verified 2026-12-02, unchanged.
- **runtime_exit_smoke** (desktop): pre-existing failure, environmental ,
  the desktop resources pipeline (pinned Node download + esbuild backend
  bundle) has never run in this environment; the test exercises real
  resources, not mocks.

### ⚠ Active multi-agent shared-tree warning

A **pi agent** session works in this same worktree on a large TypeScript
workbench/API refactor (`workspace.ts`, `workbench/src/index.ts` rewritten,
thousands of lines moved). As of 2026-12-02 01:35 it is mid-flight: the
worktree does NOT typecheck and transport tests fail at runtime BECAUSE OF
pi's in-progress surgery, not because of any migration defect, HEAD is
green. Coordination rules that protected us: one writer per path (pi owns
TS/workbench surgery, omp owns `packages/tui-rs` + wire protocol + PTY
battery + `apps/desktop` closeouts), never `git stash` unscoped in a shared
tree (it captures the other agent's work), never commit the other agent's
uncommitted files except byte-exact orphans with explicit attribution.
Future sessions: check `git status` for pi-owned dirty files before ANY
worktree-level operation, and verify HEAD, not the dirty tree, when
evaluating migration health.

### How to verify claims in this document

Never trust session reports, re-run the gate. Since 2026-12-04 the full
gate `pnpm test` includes the rust frontend parity battery as the
rust-tui-battery suite (parallel form). The canonical manual battery for
TUI migration health stays `bash scripts/rust-tui-pty/final_battery.sh`
(serial, the authority on real defects when the parallel form flakes).
For the wire protocol: `node --test
packages/workbench/src/tui-transport-server.test.ts` plus both tsc
invocations, since `node --test` does not typecheck.
