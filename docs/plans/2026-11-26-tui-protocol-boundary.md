# TUI protocol boundary and Rust migration gate

## Decision

NOMO does not start with a full Rust rewrite. It first gains a versioned terminal boundary in the existing TypeScript workbench package. The boundary separates three kinds of data:

1. static session metadata, which never contains transcript text or event payloads, while active panel and terminal capabilities remain client-owned render context;
2. paged transcript content, which uses the existing redacted `SessionEvent` channel;
3. validated operator intent, which is the only way a frontend asks the workbench to mutate state.

The first contract lives in `packages/workbench/src/tui-protocol.ts`. It is not production wiring yet. It is the narrow schema a Rust terminal client can implement against without sharing the TypeScript object graph.

## Strangler path

1. **R0 contract, this slice:** typed state snapshot, paged transcript, usage and provider status, approvals, palette metadata, terminal capability metadata and validated operator intents. Server messages are versioned envelopes for snapshots, transcript additions, session or approval changes, provider changes, intent results and diagnostics.
2. **R1 parity spike:** one simple screen in Rust with `ratatui` and `crossterm`, compared byte-for-byte against the existing renderer at 40x12, 80x24, 120x40, 160x45 and 200x48. No production launcher wiring.
3. **R2 hybrid frontend:** Rust owns terminal input and paint while the TypeScript workbench remains the orchestrator, ledger writer, policy boundary and provider adapter host.
4. **R3 selective core port:** only after parity and production-shaped evidence. Read-only ledger verification is first. Orchestration and provider adapters move last, if ever.

## Adoption gate

A Rust frontend may replace the existing frontend only when all of these are true:

- exact row count and exact column width at every matrix size;
- byte-for-byte matching snapshots for the selected fixture set;
- ASCII, unicode and nerd symbol presets match;
- monochrome and `NO_COLOR` behavior match;
- reduced motion is byte-stable;
- no terminal default background is painted;
- bracketed paste, mouse behavior, focus behavior and scrollback behavior are proven in a real PTY matrix;
- no prompt, credential, document content or unredacted tool output crosses static metadata.

If any gate fails, the spike remains an experiment and the hand-written TypeScript renderer stays canonical.

## Security boundary

The protocol does not make prompt content safe by omission. Prompt content exists only in the explicit transcript or prompt-submit channel. Static snapshots carry identity, state, counters and status. Approval decisions require an explicit decision and operator identity. Prompt submission and session creation require client-generated idempotency keys so a terminal retry cannot silently become two user intents.


## R1 spike result, 2026-11-26

A bounded spike now exists at `scripts/tui-rs-spike`. It uses `ratatui` and `crossterm`, renders the canonical monochrome Help fixture, and matches the committed TypeScript frame hash byte-for-byte at 40x12, 52x16, 80x24, 120x40, 160x45 and 200x48 for the ascii, unicode and nerd arguments. The three presets are byte identical because the canonical Help surface uses shared glyphs in all three.

This is not adoption evidence. The spike still has hardcoded fixture content, no typed protocol client, no input loop, no scrollback, no mouse or bracketed-paste behavior, no approval flow and no real PTY matrix. It proves only that a narrow static Help surface can be reproduced exactly with the current layout rules.


## R1c snapshot-shaped input seam, 2026-11-26

The isolated Rust spike now accepts a versioned JSON snapshot shaped after the R0 protocol contract. It validates the version and required wire fields with Serde, reads the session model and usage or session run-token count, and drives the Help footer from that input rather than from compile-time-only facts. The canonical fixture still reproduces every committed Help hash exactly.

This remains a narrow seam, not a protocol client. There is no snapshot runtime validator shared with TypeScript, no websocket or IPC transport, no transcript channel, no intent submission, no server events and no production wiring.


## R0b read-only workbench adapter, 2026-11-26

`tuiSnapshotFromWorkbench` now adapts the read-only `allViews` and `approvals` projections into the wire snapshot. It requires the active session id explicitly, fails closed for an unknown session, normalizes approvals through the existing boundary and never probes providers or copies active view or terminal capabilities into server state.

This is still in-process adaptation only. There is no transport server, no event stream and no production Rust wiring.


## R0c versioned NDJSON wire codec, 2026-11-26

The TypeScript boundary now has a versioned protocol envelope codec: `serializeTuiProtocolMessage` writes exactly one JSON object without owning transport newlines, and `parseTuiProtocolMessage` validates the envelope plus server-event wire shape before returning it. Required malformed versions, unknown event types and malformed transcript event shape fail closed.

The isolated Rust spike accepts either the original bare snapshot fixture or the same versioned snapshot envelope. The cross-language proof serializes an envelope in TypeScript, validates it with the TypeScript parser, passes that file to Rust and reproduces the canonical 80x24 Help hash exactly.

This is a codec only. There is still no streaming transport, intent channel, transcript subscription or production wiring.


## R2 bounded TCP transport proof, 2026-11-26

A fixture-only transport prototype now connects the isolated Rust spike to a Node TCP server. The server serializes versioned snapshot envelopes through the TypeScript codec, validates each line before writing it, sends an initial snapshot and then a changed snapshot, and the Rust interactive mode updates the visible footer in a real PTY. The proof uses only loopback TCP and fixture data.

This is not a production transport. There is no real Workbench event source, intent channel, transcript subscription, authentication, reconnect policy, backpressure policy or production wiring.


## R0d client intent envelope codec, 2026-11-26

The client direction now has the same versioned NDJSON envelope discipline as the server direction. `serializeTuiClientMessage` emits exactly one JSON object and `parseTuiClientMessage` validates the envelope before delegating intent shape and idempotency rules to the existing `parseTuiIntent` authority.

The isolated Rust spike can emit a versioned `view.select` intent for a validated protocol view. The cross-language proof runs the Rust binary, parses its output with the TypeScript client codec and recovers the exact intent. This is codec evidence only; no server executes the intent yet.


## R2a adapter-backed fixture transport, 2026-11-26

The fixture TCP server no longer treats a hand-written JSON file as the source of truth. It constructs an in-memory `SessionView` fixture and passes the read-only projection through `tuiSnapshotFromWorkbench` before serializing and validating each snapshot envelope. The Rust transport proof still observes `fixture-model` followed by `transport-model` and `tokens 777` in a real PTY.

This remains fixture-backed transport, not a real Workbench server. The projection is synthetic, there is no live event subscription, no intent execution and no production wiring.


## R2b real Workbench-backed bounded transport, 2026-11-26

The transport fixture now instantiates a real `Workbench` in isolated temporary storage, registers two contract-shaped fixture host runners and starts two real host-only sessions through the normal consent path. Snapshots served over loopback TCP are produced by `tuiSnapshotFromWorkbench(app, ...)`, so the Rust client consumes real Workbench projections rather than a hand-built `SessionView` object.

The Rust real-PTY proof sees the first host session footer (`host-fixture-a/host`) and then the second (`host-fixture-b/host`) with the truthful zero token count. Protocol, Rust unit, parity and original PTY checks remain green.

This is still not production transport. The host runners are local contract doubles, the snapshots are selected after the runs have settled rather than pushed from a live event subscription, there is no intent execution, authentication, reconnect or backpressure policy, and no production wiring.


## R2c live Workbench status stream surface, 2026-11-26

The isolated Rust spike now parses the optional transcript page and carries session status, page event count and latest sequence in addition to model and token facts. These extra facts are shown only in connected interactive mode; the non-connected Help frame still uses the canonical footer and preserves byte parity.

The bounded server now starts one real host-only Workbench run whose fixture runner emits delayed events, polls the real projection at 100 ms, and writes a new validated snapshot only when the wire payload changes. The real PTY proof observes `status running` become `status idle` with a truthful transcript page count while exact terminal bounds hold.

This is live polling, not a Workbench subscription or event-driven invalidation. Full snapshots are still sent, transcript text is not rendered, there is no intent execution, authentication, reconnect/backpressure policy or production wiring.


## R3 bounded bidirectional run.stop proof, 2026-11-26

The loopback transport is now bidirectional for one deliberately narrow control intent. The Rust interactive client carries the active session id from the snapshot, serializes a versioned `run.stop` client envelope when the operator presses `s`, writes it as NDJSON on the same TCP connection and keeps terminal input separate from protocol input.

The fixture server buffers partial client lines, validates them with `parseTuiClientMessage`, executes only `run.stop` through the real Workbench and rejects every other intent with a validated `intent.rejected` event. The cancellable fixture host runner observes the abort signal and terminates cancelled; the polling snapshot stream carries the truthful status back to Rust. No generic acknowledgement semantic is claimed for control intents: state transition or explicit rejection is the evidence.


## R4 bounded transcript text surface, 2026-11-26

The isolated Rust client now carries the latest assistant transcript text from the protocol page and renders it only in connected interactive mode. The non-connected Help frame remains the canonical byte-parity surface. The fixture host runner emits an early bounded assistant message before it waits, so the real PTY proof sees `live transcript visible` while the run is active and then verifies `run.stop` cancellation.

This is a narrow proof surface, not a chat view: no scrolling transcript, role separation, markdown rendering, paging, prompt composer or production wiring exists.


## R5 bounded transcript rows, 2026-11-26

The connected Rust surface now carries the newest eight non-empty transcript rows in ascending order and renders each as a bounded `kind text` row before the static Help reference content. Rows are wrapped through the same cell-width pipeline and remain inside the exact terminal frame. Canonical non-connected Help parity is unchanged.

This is still a proof surface rather than a chat view: no scrolling, role styling, markdown, pagination controls, composer or production wiring exists.


## R6 connected transcript viewport, 2026-11-26

Connected interactive mode is now a separate live Chat proof surface rather than Help content with transcript rows prepended. It renders only protocol transcript rows in the body, keeps the newest 100 non-empty events bounded by the protocol page, wraps through the same cell-width pipeline and starts pinned to the bottom. `Up/Down`, `k/j`, `PageUp/PageDown`, `Home/End` and `g/G` scroll the wrapped viewport; the footer carries a compact `sc` offset and live key help no longer claims Escape returns to Chat.

The fixture host runner emits thirty small assistant rows before the visible final row. The real PTY proof scrolls to the oldest row with `g`, returns to the bottom with `G`, and then proves `run.stop` cancellation. Canonical non-connected Help parity remains unchanged.

This is a transcript viewport proof, not the product chat composer: no markdown, role styling, horizontal virtualization, keyboard focus model, prompt input or production wiring exists.


## R7 incremental transcript and session streaming, 2026-11-26

The bounded server now sends exactly one full snapshot when a client connects. While the selected session remains append-only, subsequent wire traffic is granular: each new transcript row is emitted as a validated `transcript.appended` event and each changed session summary as a validated `session.updated` event. A session change or sequence regression falls back to a fresh full snapshot rather than silently patching mismatched state.

The Rust client now keeps sequence-bearing transcript rows, applies transcript and session updates incrementally, deduplicates by sequence, caps the retained page at 100 rows and preserves canonical non-connected Help parity. The real PTY proof still scrolls through incrementally supplied rows and cancels through `run.stop`, so the granular wire path is required for the observed transcript.

The transport is still polling-based. There is no Workbench invalidation subscription, usage/provider/approval incremental event, composer, authentication, reconnect/backpressure policy or production wiring.


## R8 event-driven Workbench invalidation, 2026-11-26

Workbench now exposes a narrow additive `subscribe(listener)` invalidation API. Notifications are coalesced into a later microtask, so observers never run inside a partially applied mutation; listener failures are contained. State persistence and session transcript events both invalidate subscribers. This is an invalidation signal, not a mutable event stream and not a promise that every future domain object will have its own event type.

The bounded transport server no longer polls at 100 ms. Each connection still receives one initial full snapshot, then a subscription causes the projection diff to emit granular `transcript.appended` and `session.updated` events when Workbench state changes. The real PTY proof passes with polling removed, including scrollback and `run.stop` cancellation.

Remaining limits are explicit: invalidation is coalesced rather than typed end-to-end, usage/provider/approval changes do not yet have dedicated incremental transport handling, and there is still no composer, authentication, reconnect/backpressure policy or production wiring.


## R9 bounded composer and session.create proof, 2026-11-26

The connected Rust proof surface now has a deliberately narrow composer. `i` enters prompt input, printable ASCII/Unicode characters and Backspace edit a bounded 500-byte buffer, Escape cancels the composer, and Enter serializes one validated `session.create` client envelope with a fresh protocol-shaped idempotency key. While composing, `q` is input rather than quit; outside the composer `q` and Escape retain their existing meanings.

The fixture server executes only this explicit creation intent by starting another real host-only Workbench run whose task is the supplied prompt. Creations are deduplicated by idempotency key, the active projected session switches to the created run and the server emits a validated `intent.accepted` after the run exists. The Rust client ignores the acknowledgement visually; the real PTY proof instead observes the created prompt in the live transcript. This exercises the envelope, idempotency boundary, server validation and projection switching, not provider-backed session creation.

This is not production chat input: no cursor movement, paste handling, editing keys, multiline input, validation display, model selection or provider semantics exist. Concurrent creation ordering is deliberately outside the single-client fixture proof.


## R10 bounded session selection and projection switching, 2026-11-26

The protocol now validates a narrow `session.select` client intent. It is projection control, like the existing view intent, not a domain mutation and therefore carries no idempotency key. The Rust client keeps the snapshot session list, cycles it with `[` and `]`, sends the selected session id as a versioned envelope and resets scroll to the bottom when a snapshot changes the projected session.

The fixture server validates the id against the current snapshot session list, switches only its active projection and publishes immediately because projection selection is server-local rather than a Workbench mutation. Session creation also publishes deterministically after creation. The real PTY proof creates a second session, moves back to the initial cancelled host run with `[`, returns to the created run with `]`, and observes each transcript's distinct final row across terminal wrapping.

This is bounded selection, not a session manager: no fuzzy search, titles, ordering control, multi-client ownership, unread markers, transcript paging across the wire or production semantics exist.


## R11 composer editing, bracketed paste and control-safe rendering, 2026-11-26

The Rust composer is now cursor-aware rather than append-only. Left/Right/Home/End move by Unicode scalar boundaries, Backspace/Delete edit at the cursor, Ctrl+U clears the buffer, Alt+Enter inserts a newline where the terminal reports it, and a bounded 500-byte insert path is shared by typing and paste. The composer display uses an explicit `▏` insertion marker; `q` remains text while composing.

Interactive mode enables bracketed paste and disables it before restoring the terminal. `Event::Paste` inserts the pasted payload at the cursor instead of interpreting it as keystrokes. Control characters can no longer corrupt exact row geometry: rendering maps newline/carriage return to `⏎` and other control characters to spaces. The real PTY proof pastes `hello
rust composer` as one bracketed paste, submits it, and observes the sanitized transcript row through real Workbench projection.

This is still not a full editor: no terminal cursor positioning, selection, undo, clipboard integration, word movement, multi-line viewport or soft-wrapped editing exists. Alt+Enter depends on terminal key encoding; bracketed paste is the proven multiline path.


## R12 semantic transcript label styling, 2026-11-26

The connected Rust surface now applies semantic terminal styling to the first transcript role token while preserving the exact rendered text. `assistant`, `user`, `tool`, `error` and `usage` labels receive distinct foreground colors when color is enabled; role emphasis degrades to bold/dim modifiers when `NO_COLOR` is set. No background is painted and continuation text remains unstyled, so user-authored content is not recolored or rewritten.

Static canonical rendering intentionally stays plain and byte-stable. The styled path exists only in connected interactive mode. A TestBackend unit check proves that the role label carries the expected style while the emitted cells keep the same text. Real PTY transport and parity gates remain green.

This is semantic label styling, not full theme support: no palette configuration, markdown syntax highlighting, style-aware wrapping, contrast audit or theme persistence exists.


## R13 transcript scrollbar and viewport position, 2026-11-26

The connected transcript viewport now uses its already reserved rightmost padding column as a bounded scrollbar whenever the wrapped transcript exceeds the visible body. `│` is the track and `█` is the thumb. Thumb size is proportional to visible rows over total wrapped rows; its position is inverted from the bottom-relative scroll offset, so bottom-pinned scroll `0` places the thumb at the bottom and maximum scroll places it at the top. The marker never narrows transcript text because body rendering already reserves trailing padding.

Canonical non-connected Help rendering is unchanged. Unit assertions cover top and bottom thumb positions and exact frame width; the real PTY transport proof asserts that the thumb is visible in the live scrolling transcript.

This is a positional scrollbar, not a minimap: it carries no content density, mouse hit target, drag behavior, unread marker or semantic styling.


## R14 anchored scrollback under live append, 2026-11-26

The connected Rust viewport now distinguishes bottom-pinned following from anchored reading. Scroll `0` still follows the newest row. Any nonzero scroll offset is increased by the number of newly wrapped rows that arrive while the user is reading, so the same content stays in place instead of drifting downward. Session projection changes still reset to bottom because they replace the viewed transcript.

The fixture host emits bounded heartbeat rows while waiting for cancellation. The real PTY proof scrolls to the oldest row, waits through additional live appends, and verifies that the oldest row remains visible before returning to bottom. Canonical non-connected Help parity remains unchanged.

This is row anchoring only. There is no unread/new-message pill, per-event identity anchoring across wrapping changes, mouse interaction or production chat behavior.

## R15 live application chrome, 2026-11-26

Live application chrome now shows status and session position in the connected Rust header, with compact key hints. Canonical Help parity is unchanged. Evidence: cargo 15/15; transport PASS; parity 1/1; PTY matrix PASS; protocol 14/14. Limit: proof chrome only, no production wiring.

## R16 mouse wheel scrollback, 2026-11-26

The connected Rust proof now enables mouse capture, maps wheel up/down to three-line scrollback movement, and disables capture before terminal restore. Real PTY proof uses SGR wheel sequences to reach the oldest transcript rows and return to bottom. Evidence: cargo 15/15; transport PASS including mouse wheel; PTY matrix PASS; parity 1/1. Limit: wheel scrolling only, no click/drag/selection/production wiring.

## R17 production wiring landed, 2026-11-30

The plan's final phase is now implemented on `main`: the production transport
server executes validated intents against a real Workbench over stdio pipes,
the new `packages/tui-rs` crate renders through `/dev/tty`, and
`nomo tui --frontend rust` wires them end-to-end. The PTY integration proof
observed a real provider answer painting through the full chain with clean
terminal restore. The protocol additionally carries `transcript.page` /
`transcript.paged` paging (r7), closing the gap the transport server's review
recorded. Remaining honest limits live in `.nomo/work-state.json` nodes rs1-rs4
and r8: no markdown/panels beyond the session picker in flight, no reconnect,
in-memory transcript window only.

## R18 client extension waves, 2026-11-30

The Rust client now pages older transcript rows through `transcript.page` with
single-in-flight discipline (2000-row cap), renders a hand-rolled markdown
subset for assistant rows (fenced code, inline emphasis, headers, links),
carries a session picker, a per-hold approvals panel with decision reasons, a
one-row footer strip, and a drift-proof help panel generated from its key
catalog. Composer gained word movement, kill-to-end and in-memory history.
Session labels derive client-side from the first user transcript row because
the wire contract tightening removed prompt-derived titles from static
metadata entirely, the adoption gate's "no prompt content in static
metadata" now holds exactly, verified by the updated contract test.
cargo test: 70 passed. PTY-verified end-to-end after each wave.

## R19 operator surface extensions, 2026-11-30

The wire protocol now carries project access end-to-end (r14): the snapshot
may carry `projectOffer` with only display-safe metadata, canonical root,
skill ids, lock-drift hashes and the sandbox label; skill content never
crosses the wire because the server holds the material in memory and executes
`confirmProjectAccess` itself. The client decides through the exactly-once
`project.decide` intent. Incremental publishing treats any offer change as a
full-snapshot trigger, since no granular offer event exists. CLI flags
`--session`, `--project` and `--skill` are now supported by
`--frontend rust`; `--import-provider` and `--once` remain refused. The
client additionally gained slash command interception (r11, slash text never
reaches the model), a Ctrl+P command palette over wire palette metadata,
panic-safe terminal restore with operator-visible panic reporting, transcript
search over the retained window, and mouse wheel scrollback (r13).

## R20 wire model catalog, 2026-11-30

The snapshot now carries `modelCatalog`: every configured provider as a
picker row (id, name, attached flag, catalog status) with models only on the
attached provider, idle providers are rows, not payload, so the wire cost of
an unconnected catalog is a few bytes per provider. Validation pins the shape
(positive integer context windows, bounded text fields). Client-side model
selection stays client-owned render context: a chosen model is forwarded on
the next `session.create`, matching the TS semantics of `/model` for new
conversations.

## R21 client data panels, 2026-11-30

The client now ships a model picker over the wire catalog (r15): provider
grouping with glyph markers, filter narrowing, `/model` slash command, and
selection forwarding strictly into `session.create`, mirroring the TS
`/model` new-conversation semantics, never mutating a running conversation.
cargo test 103/103. Open rendering gaps remaining for full parity: markdown
tables and blockquotes, the minimap, mouse hit-testing beyond the wheel, and
the deferred wire surfaces (ledger panel, documents/diff, usage history,
settings, reconnect/backpressure policy), each a strangler wave of its own.

## R22 rendering parity closes, 2026-11-30

Markdown tables and blockquotes landed in the hand-rolled subset (r16): tables
render as width-adaptive plain-text grids with unicode display-width padding,
alignment and three-stage honest compression, ragged rows degrade to verbatim;
quotes carry gutter bars per nesting depth with dim styling. Scroll anchoring
shares the identical row constructor with the frame. cargo test 114/114, PTY
smoke 13/13 including narrow-terminal compression.

## R23 minimap closes rendering parity, 2026-11-30

The conversation minimap landed in the Rust client (r17), mirroring
`packages/cli/src/tui/minimap.ts` exactly: per-kind positional glyphs in both
presets, sequence-gap rows, the pinned TS position sampling, viewport override
markers, click/drag proportional navigation clamped at both ends, dual-rail
geometry at 72+ columns with the rail costing exactly one transcript column
through a shared width helper. cargo test 125/125. This closes the last
documented rendering gap: markdown subset, tables, blockquotes, minimap,
mouse wheel and hit-testing are all in. What remains are wire surfaces, not
rendering: the ledger, documents/diff, usage-history and settings panels each
need server-side projections of their own (strangler waves), plus the
reconnect/backpressure policy. `--import-provider` stays TS-only as deep
provider machinery; `--once` stays TS-only by design.

## R24 usage wire surface, 2026-11-30

The snapshot now carries `usagePanel`: per-record provider usage exactly as
the transcript window reports it (input/output/total tokens, cost, model),
harness-reviewer spend excluded, absent numbers never flattened to zero.
Session-scoped, server-aggregated, riding every snapshot. Wire-validated;
live smoke on production data verified real records with measured tokens and
honest cost absence. This is the first wire-surface panel wave; ledger and
documents surfaces follow the same strangler shape.

## R25 reconnect and backpressure analysis, 2026-12-01

Topology decides what reconnection can mean. The transport server lives in
the CLI's node process; the Rust client is its spawned child; the versioned
NDJSON pipes are the only channel. Death modes: when the client dies the
pipes close, the server write path throws or closes, the runner settles the
frontend exit code and the CLI exits; when the server dies the client's
stdin reaches EOF, the input thread raises ServerGone and the client exits
after restoring the terminal. There is no third party to reconnect to ,
the workbench state dies with the process that owns it. True reconnection
would require a daemon architecture where the server outlives any client,
which is exactly the socket-and-authentication surface the in-process
design exists to avoid. **Decision: reconnection is out of scope for the
wire protocol; the security boundary stands.**

What remains is backpressure, and the audit found one real exposure. The
server's ordered write queue (`pendingWrites` in the transport server) is
unbounded: when the stream is full the lines stay queued and resume on
drain, which is honest delivery but no bound. A client process stopped
(SIGTSTP) or stalled while a long streaming run continues makes the queue
grow for the run's duration, at model-streaming event rates this is small
per second but unbounded in total. Coalescing queued granular events is not
available: the streaming invariant requires the client to hold either a
full snapshot newer than every mutation or every granular event since the
last one, so dropping a superseded delta silently breaks reconstruction.

**Decision: bounded queue with honest disconnect.** A cap (order: 8 MiB of
queued wire bytes) at which the server closes the connection rather than
buffering without bound. A client that cannot keep up is dropped explicitly
- the close is itself the honest signal, surfaced to the operator as the
client's ServerGone exit, instead of memory growing invisibly. The cap is
two orders of magnitude above anything an interactive session produces, so
only the pathological case ever hits it. Implementation is a wave-sized
change to the transport server's flush path plus a server test and a client
exit-path check; scheduled after the read surfaces close.

**Correction, r22b implementation, 2026-12-01**: the implementation
discovered the exposure's true shape, node streams consume chunks even when
`write()` returns false, so the write queue itself can never grow without
bound. What grows is the stream debt: bytes handed to the stream that never
drain. The cap therefore tracks debt-since-last-drain rather than queue
length; the decision and its honesty shape stand, the accounting changed.
A second discovery: in process arrangements where the node parent is the
posix session leader, its death delivers SIGHUP to the foreground group
before stdin EOF propagates, so the client dies by signal without running
its exit path. In real production the operator's shell leads the session
and EOF is the true signal; the wrapper scenario is a genuine remaining
product gap, recorded for a later decision.

## R26 mutation-wave design, 2026-12-01

Read surfaces close with settings (r21). What remains unwired in the Rust
client are mutations, and each class needs its own honesty analysis before a
wave is scheduled. Ordered by consequence:

**workspace.undo.** The TS surface's discipline is the contract: `/undo`
previews through `undoPreview`, the operator confirms a specific diff, and
the apply path re-previews and refuses when the canonical preview drifted.
Over the wire the server must own that check, because the operator confirmed
a particular transition, not whatever state is current when the intent
arrives. The intent therefore carries the preview digest the operator
confirmed (`confirmedPreviewDigest`); the server recomputes the preview,
compares, and rejects with a drift error rather than applying blindly.
Idempotency: the key discipline of session.create applies, an undo is a
signed ledger append, so a retried key must return the same accepted outcome
without double-applying. The client side is a confirmation overlay fed by a
preview the server projects into the documents surface; the digest never
leaves the channel as content, only as hash.

**settings.patch.** Naturally idempotent: setting a key to a value converges.
`patchHarnessSettings` already validates and clamps; over the wire invalid
patches surface as intent.rejected with the validation message, never
silently clamped into a different value than the operator typed. The
settings panel republish echoes the applied state, so the operator sees what
the harness actually resolved. `permissionMode` stays refused, authority is
not a preference, and the wire must not become a path around that.

**Provider operations.** The TS surface's deep provider machinery
(`--import-provider`, configure/test flows) stays TS-only by design; what
the Rust client may eventually carry is the read surface (provider status,
already wired) plus model selection, which already exists. No further
provider mutation wave is planned; if one is ever scheduled it requires its
own approval analysis because provider credentials cross the boundary.

Wave order: undo first (highest operator value, richest analysis done),
settings writes second (mechanical once undo's intent machinery exists).
Both after the bounded-queue implementation, since mutation waves raise the
cost of a silently stuck client.

## R27 full parity inventory, 2026-12-01

The earlier audit undercounted: the TypeScript TUI's slash registry is far
wider than the read surfaces. The honest inventory, classified:

**Wire surfaces in progress or done**, transcript, approvals, models,
project offer, usage (r18), ledger (r19), documents (r20), settings read
(r21 running).

**Mutations, TS-only so far, scheduled after the bounded queue**, `/undo`
and `/rewind` (signed workspace mutations, drift-checked, R26 analysis),
`/settings` writes, `/rename` (session metadata mutation, trivial but a wire
intent), `/compact` (server-side compaction with its own re-check
discipline, workspace.ts prepareCompact), `/recovery` (recovery job
lifecycle), `/export` (ledger/chat/document export; the TS surface gates
ledger export on verification success, the wire must carry that gate, never
export unverified chains silently).

**Conversation surfaces, TS-only so far**, `/queue` (queued prompt
inspection and resume), `/branch` (branch at sequence), `/resume` and
`/open` (session navigation beyond the picker the Rust client already has),
`/document` and `/open` deep links into the documents surface.

**Client-owned render context, no wire ever**, `/theme` and `/keybindings`
(render preferences; the Rust client keeps its own fixed render behavior for
now, parity here means implementing client-local configuration, not a wire
surface), `/filter` (client-side transcript filtering).

**TS-only by design, permanently**, `--import-provider`, `--once`,
`/connect` and `/login` (provider credential flows crossing the deepest
authority boundary), `/mcp`, `/conformance`, `/agent-file`, `/policy-file`,
`/hook-file`, `/connector-file`, `/project-file`, `/revoke-agent`, `/role`,
`/subagent`, `/harness` cloud operations, deep provider/agent/harness
machinery whose migration is not planned; the Rust client is the operator
surface, not the administration surface. If any of these is ever scheduled,
it requires its own boundary analysis first.

This inventory replaces the earlier "remaining surfaces" list; wave order
stands: read surfaces close with r21, then the bounded write queue, then
mutations in R26 order, conversation surfaces after.

## R28 SIGHUP survival decision, 2026-12-01

The r22b discovery has a clean resolution. The client's lifecycle is defined
by its pipes, not its controlling terminal: stdin EOF is the death signal
that matters, because the pipes are the only channel and the workbench dies
with the process that owns them. SIGHUP exists for terminal hangup, and the
client's terminal (/dev/tty) is a display device here, not a session
lifeline, when the terminal itself closes, writes to it start failing and
the client's error path exits anyway, so no SIGHUP semantics is needed for
that case either.

**Decision: the client ignores SIGHUP.** In the wrapper scenarios where the
node parent is the posix session leader, the client then survives the
parent's abnormal death long enough to read stdin EOF, run its exit path,
restore the terminal and print the server-closed line, the operator always
gets the explanation. In normal operation nothing changes: EOF was already
the signal. The change is one line of client signal setup plus a crate test
that the handler is installed before the input thread starts; no wire or
server surface is involved. Scheduled with the conversation-surface waves,
since it is client-only and small.

## R29 mutation wave roadmap, 2026-12-01

Wave sequence fixed by dependency depth, each with its brief or analysis:

1. **r23a undo-over-wire** (in flight): the first mutation. Preview/confirm
   with server-side drift digest, exactly-once cache, operator `tui-operator`.
2. **r23b settings writes**: validation-first rejection over silent clamping;
   atomic multi-key patches; permissionMode refused. Brief: r23b.
3. **r23c session metadata** (`/rename`, `/archive`): patchSession keys
   validated atomically; the republish must carry renames or the operator
   sees a silent no-op. Brief: r23c.
4. **r24 compact**: drift key is the transcript tail sequence the client
   last saw; the TS confirmation copy is the contract verbatim ("token
   savings are unknown, no provider summarization is promised"). Brief: r24.
5. **r25 export**: server-side export recommended over wiring the content ,
   the analysis in the export note: the verification gate lives server-side,
   generated filenames with wx+0600 mirror TS exactly, no client-supplied
   path ever. Host filesystem write authorization analysed there.
6. **r26+ rewind and recovery**: the heaviest surface, operation-set
   selection with dependency warnings, durable crash state, recovery jobs.
   Not analyzed in detail yet; the undo wave's machinery is its prerequisite
   and its operator flow deserves its own R-section when scheduled.
7. **Conversation surfaces** (`/queue` resume, `/branch`, `/resume`,
   `/open` deep links) plus the client-only SIGHUP ignore (R28): after the
   mutations, since each borrows the intent machinery they establish.

`/filter`, `/theme`, `/keybindings` stay client-local whenever scheduled;
the TS-only administration surfaces stand as classified in R27.

## R30 mutation propagation discipline, 2026-12-01

A systematic fact every mutation wave must implement, corrected after the
r23b audit disproved the first version of this section. **The original
analysis was wrong**: it claimed the operator-mutation methods persist
without notifying. In fact `persist()` itself calls
`notifyStateListeners()` at its tail (index.ts, the method's last
statement), so `patchSession`, `patchHarnessSettings`, and `compact` all
propagate through the normal subscribe/publish path with no help. The error
came from reading the mutation methods' own bodies and missing that the
notification lives one frame deeper, inside persist. The corrected
discipline: reactive propagation exists and works, but it is asynchronous ,
the subscribe callback schedules a publish that races the intent response.
A wire intent handler therefore still calls `publish()` explicitly after
applying, not because the echo would otherwise never arrive, but to order
it: the snapshot carrying the mutation's effect precedes `intent.accepted`
on the wire, so a client that reacts to acceptance already holds the truth
it accepted. Each wave's transport test asserts the ordering against the
emitted snapshot, not the mutated state. The workbench's own notification
discipline is shared with every consumer and the wire surface does not
reshape it.

## R31 session title on the wire, 2026-12-01

The rename wave surfaced a contract question. `tuiSessionSummary` omits
`title` deliberately: titles are derived from prompt text at creation, and
the protocol keeps prompt content out of static metadata. The derivation is
create-time only, a title is never overwritten by later prompts, so an
operator-set title through `/rename` is durable session metadata, not prompt
content. The minimization argument is weaker than it looks: the transcript
channel already carries the full prompt, so a derived title adds no new
exposure.

**Decision: carry the title whenever it differs from the create-time
derivation, keep eliding it when it matches.** The derivation is computable
server-side without any new state: the derived title is the first user
prompt's text trimmed to 80 characters, and the transport reads the same
session events the workbench holds. A title that differs from that
derivation cannot be prompt content placement, it is metadata someone
chose, so carrying it violates no minimization; a title that matches stays
absent and the client derives from transcript rows as today. Branch titles
(`parent title + " (branch)"`) differ from the first-prompt derivation and
ride along, which is correct: they are chosen structure, not prompt text.
The edge case, an operator renaming a session to exactly its derived
title, is a true no-op rename and invisibility is the honest rendering of
it. This needs no workbench change, no per-connection tracking, survives
restarts, and works for renames made through any surface, because the
distinction is computed from truth rather than remembered from intents.

## R32 endgame, parity definition and default-flip criteria, 2026-12-01

The migration is nearly exhausted. What "parity" means, precisely:

**Done on the wire (waves r18-r28):** transcript + paging, approvals,
models/provider status, project offer, usage, ledger, documents/diff,
settings read+write, undo, session metadata, compact, export,
rewind/recovery, queue/resume/open/branch. Bounded write queue with honest
disconnect. Wire input/output byte caps. Idempotency payload-identity
binding across every mutation.

**Landing next:** document editing (r31), client-local surfaces, SIGHUP
ignore, /filter, /verify decision (r32).

**Client-local permanently (no wire by design):** terminal.* / theme.* /
chat.* render context, keybindings, clipboard copy. `/import-provider` and
`--once` stay TS-only flags, refused with explicit errors rather than
silently dropped.

**TS-only permanently:** provider/harness administration (mcp, conformance,
agent-file, policy-file, hook-file, connector-file, project-file,
revoke-agent, role, subagent, harness cloud). The rust client is the
operator surface, never the administration surface.

### Default-flip criteria (`--frontend` default becoming `rust`)

1. All operator-surface waves landed, green across the PTY battery.
2. TS-only flag refusals documented in `--help`: an operator hitting them
   gets directed to `--frontend ts` explicitly.
3. The TS frontend stays available through a deprecation window, the
   strangler keeps both until real usage (not enthusiasm) shows the rust
   surface covers what operators need.
4. The wire protocol version discipline means mixed-version chains fail
   loudly, the flip changes only which client spawns, never the protocol.
5. **The flip itself is a human product decision, not an autonomous one.**
   These waves prepare the technical ground; the operator of the repository
   decides when.

### What the endgame is not

Not a rewrite of the TS frontend, not a deprecation commitment, not a date.
The audit posture stays: every future mutation wave implements the R30
propagation discipline, every surface carries honest absence rather than
fabricated zeros, and the PTY battery gates every wave end-to-end.

# R33 server-death and respawn semantics, decision record, 2026-12-02

The r22 audit asked whether the rust client should auto-reconnect when the
transport server dies. Decided: **no reconnect on the client, honest exit is
the correct and final posture**, because the reconnect premise does not
exist in this architecture.

Evidence. The transport server is not a network peer, it is a stdio
framing layer around the workbench object living inside the CLI host
process (`rust-frontend.ts` wires `createTuiTransportServer` to the child
stdin/stdout of one in-process workbench). Session state, transcript,
approvals, queued prompts, undo history, lives in that host process, not
in any durable store the wire could reattach to. When the server dies the
host process died with it; there is nothing alive to reconnect to. A
respawned host starts with EMPTY state, so a "reconnected" client would
either print a fabricated continuation of a dead session or silently drop
the operator into a fresh session, both are lies the honest-absence
discipline exists to prevent.

What the wire does instead (verified by r22b PTY in the production-faithful
topology): server death reaches the client as stdin EOF; the client
restores the terminal FIRST, prints the honest stderr line naming the lost
connection, and exits rc 0. The recovery surface for genuinely interrupted
work is the workbench's own recovery journal (`workspace.recovery-status`,
r27), which survives process death because the journal is durable, the
next session surfaces the interrupted job honestly rather than pretending
the old one continued.

Operator-facing consequence: `q`/EOF/server-death all converge on the same
exit discipline. The workspace-runner level respawn question (should the
CLI restart a crashed frontend child) is settled the same way, no silent
respawn, because the respawned child would connect to a stateless workbench.

# R34 provider operations, decision record, 2026-12-02

The migration plan's r23 mutation-wave analysis listed "provider
operations" as a candidate wire surface. Audited against the TS tree:
**the TS TUI has no provider-mutation surface at all**, so there is nothing
to migrate and the wave is vacuous.

Evidence. Provider administration in NOMO is CLI-command-level:
`nomo provider add|list|remove` (argv.ts command registry), the
`--import-provider` and `--once` flags, and the models catalog picker. The
TUI's provider surface is read-only status, `providerRows`/`providerGlyph`
render connection state; the rust client's `/model` picker sets the default
model through the session-metadata wire (r23c) and catalog reads ride the
snapshot. No TS TUI keybinding or slash command pauses, retires, or
reconfigures a provider, grep across `packages/cli/src/tui/` finds no
such mutation path.

Correction (2026-12-07): `nomo provider add|list|remove` never existed in
`packages/cli/src/argv.ts`; current provider administration is
`nomo tui --import-provider SOURCE-ID` plus environment credentials. This
corrects the evidence wording only; the decision that the TS TUI has no
provider-mutation surface remains verified.

Decision: provider administration stays CLI-only permanently; it is
TS-only-by-design in the exact sense the plan already applied to
`--import-provider` and `--once`. The rust TUI is feature-complete for
provider interaction when it can read catalog + status and select the
session model, all three are wired and PTY-verified.

# R35 clipboard copy, decision record, 2026-12-02

The TS TUI copies transcript selections to the system clipboard through
OS commands (pbcopy/darwin family), with an OSC 52 primitive as bounded
user-initiated fallback (audits U5a/U5b in the completion audit).
Assessed for the rust client: **deferred permanently, decision recorded.**

Rationale. Clipboard copy is a terminal-escape surface, not a wire surface
- the rust client could implement OSC 52 identically without any protocol
change. The cost-benefit does not close: the transcript the operator sees
is already selectable with native terminal mouse selection in every
terminal the rust client targets (the client never enables mouse capture,
deliberately, drag-select stays native), and tmux/screen users have their
own copy-mode. OSC 52 acceptance is silently dropped by terminals that do
not acknowledge it, which makes the feature unverifiable in the PTY battery
- an unverifiable surface violates the wave discipline that every shipped
surface carries end-to-end proof.

The honest posture stands: no clipboard keybinding exists in the rust
client, `/help` does not promise one, and the mouse-selection path is the
documented copy mechanism.

**Superseded 2026-12-02 by wave r33.** The verification objection dissolved:
the PTY battery CAN verify this surface end-to-end, because the OSC52
sequence bytes reach the pty master deterministically when the OS ladder is
hidden by a PATH scrub, and the system path round-trips through real
pbpaste. Ctrl+Y now copies the composer draft through the exact TS ladder
(OS commands, 2-second timeout, no shell; OSC52 fallback bounded at 64 KiB,
never truncated), the copy runs on a detached thread so the UI never blocks,
and outcome notices ride the new notice band (the layout change the wave
forced: asynchronous outcomes were structurally invisible inside the
composer-row precedence, a pre-existing defect affecting undo and recovery
outcomes too). r33 PTY driver 16/16 green including byte-exact payload
comparison, cargo 229/229, battery 16/16.

# R36 queue restore recovery-gating, decision record, 2026-12-02

The queue-restore keybinding wave (r32 completion) surfaced one wire
question: the TS TUI refuses queue restore while a recovery pause gates the
session (`queueBlockedByRuntime` consults per-run states `unknown`,
`stopping`, `paused`). The wire carries no per-run state, `WireSession`
exposes a session-level status string only.

Decided: **no wire extension; the workbench is the authoritative gate and
that is sufficient.**

Reasoning. The gate in TS protects the operator from restoring a prompt
whose immediate submission would collide with recovery machinery. But
restoration itself mutates nothing, it is composer text. The collision
point is the SUBMIT, and the submit path is already gated authoritatively:
recovery pause states reject or queue the submission at the workbench,
which owns the truth regardless of which client frontend is attached. A
client-side refusal would be a convenience hint, not a safety property ,
and hints that must mirror authoritative state are exactly the duplication
class the wire boundary exists to eliminate. The rust client therefore
restores unconditionally when a queued prompt exists; if the operator
submits during a genuine recovery pause, the workbench's own gating answers
honestly, identical to what a TS client pasting the same text manually
would experience.

Cost accounted: one cosmetic divergence, TS shows "Queued prompt is
paused after recovery" at restore time, rust shows nothing until submit.
Accepted deliberately: the divergence is a notice-timing difference, never
a state-truth difference.


## Spike retirement, 2026-12-02

`scripts/tui-rs-spike`, `scripts/src/tui-rs-parity.test.mjs`,
`scripts/src/verify-rust-spike-pty.py` and `scripts/src/verify-rust-spike-transport.py`
are removed. The experiment they served is answered: the production client in
`packages/tui-rs` grew out of this spike and is verified by its own contract
tests plus the PTY battery in `scripts/rust-tui-pty/` against the real
production chain.

The parity gate failed on 2026-12-01 because the canonical TypeScript Help
surface legitimately evolved (waves r0-r18 regenerated
`visual-snapshots.json`) while the spike hardcoded the old frame. That failure
is false signal: byte-for-byte parity with the TypeScript renderer was an
experiment entry condition, never an adoption invariant, and the production
client deliberately diverges from the TypeScript surface (own keymap, own
panels). Updating a frozen experiment to chase a moving surface it no longer
needs to match is maintenance of dead code; the honest resolution is removal.

The experiment's evidence stays in this document and the work log. What the
spike proved, ratatui and crossterm can reproduce the layout exactly, carried
into the production client decision and does not need a live gate to remain true.


## R22 reconnect and backpressure analysis, 2026-12-02

**Verdict: there is no reconnect surface to build. The problem decomposes and every part already has an owner.**

### Process topology decides everything

The production chain is one process pair: `rust-frontend.ts` spawns the rust
client as a child and runs the transport server in its own process, wired to
the child's stdio. Server and client lifetimes are therefore joined by
construction: if the client dies, the pipes close and the server closes; if
the server dies, stdin EOF is the client's death signal (the client reads EOF,
restores the terminal, prints `server closed the connection` to stderr, exits
0). There is no third party and no long-lived endpoint a client could
reconnect to.

True reconnect semantics would require a detached server that outlives any one
client. That is a different architecture: the workbench would host a session
daemon, clients would attach and detach, and the protocol would need snapshot
catch-up on attach (it already has it: the full snapshot is the join state).
Designing that daemon is a product decision about multi-attach and session
sharing, not a wire-surface gap. Until that product decision exists, adding
client-side reconnect code would manufacture an endpoint nothing provides.

### What survives a server death today

Workbench state is durable (ledger, documents, session records on disk), so a
fresh `nomo tui` invocation resumes the same workspace and session history.
What is lost: in-flight run streaming position and the operator's scroll
context. Both are honest losses, not corruption: runs reconcile through the
existing run-state machinery on the next start. No extra recovery wire is
needed for correctness.

### Backpressure is already honest at both ends

The server queues outbound lines when the pipe reports full and resumes on
`drain`; nothing is dropped silently (`streamDebt` accounting in the transport
server). The client consumes line by line with no unbounded buffering because
the server bounds every page and panel before serializing. The one direction
with no flow control is client-to-server intents, which are operator-paced
keystrokes: a human cannot out-type a pipe. Machine-generated intent floods
(the batch confirmation paths) are bounded by the wire input byte cap
(`TUI_WIRE_INPUT_MAX_BYTES`, 1 MiB per client line) and fail closed, which is
correct behavior for a flood, not a backpressure defect. The outbound queue is
likewise capped (`TUI_WIRE_QUEUE_MAX_BYTES`, 8 MiB of undrained stream debt)
with an explicit close on overflow rather than unbounded memory growth.

### What remains genuinely open

- Client death while a run streams: the server closes cleanly today, and the
  run continues inside the workbench until the workbench host itself exits.
  Whether the host should keep headless runs alive after the last client
  detaches is again the daemon product decision above, not a wire fix.
- A hung client (no reads, no exit) keeps the server's outbound queue growing
  within the pipe's capacity and then parks writes. The server does not need
  a liveness probe of its own child: the kernel closes the pipe when the
  client process dies, which covers every death mode except a live-but-stuck
  client, and a stuck client is the operator's visible problem already.

**Conclusion.** r22 closes as analyzed-not-implemented: no wire surface is
missing. The only honest future work is the multi-attach daemon product
decision, which belongs to product planning, not to this migration. Recorded
so the question stops re-opening per wave.

# R37 operator-surface parity audit, final classification, 2026-12-02

The R27 inventory missed classification precision for the wide registry.
A full evidence-backed audit of every unwired TS slash command (each
verdict cites the dispatch line and data source in workspace.ts) splits
the remaining surface into five buckets:

**Wire candidates, the remaining strangler waves**, ordered by operator
value: `/runs` (workbench.runs(), live run states and reconciliation
flags, wave r34 in flight), `/health` (healthChecks aggregation over
providerState/runs/connectors/allViews/proofs, all server-recomputable),
`/tools` (availableTools catalog + schemas), `/memory` (retained history
breakdown), `/context` (session/workspace/agent numbers), `/policy` +
`/permissions` (connector consent state), `/projects` (listProjects
catalog), `/diff` + `/diff-next` (per-operation before/after interactive
viewer, distinct from the documents ops log; requires operation
before/after content on the wire - check payload before scheduling).

**Mutations, each needing its own R26-style analysis before scheduling**,
`/retry` (branch + resend with idempotency key), `/share` (redacted
reviewed local export, belongs to the r25 export machinery family),
`/attest` (server-computed signed attestation document, deep signed-
evidence machinery, own boundary analysis mandatory).

**Client-local permanently, no wire ever** (data already on the wire or
pure render context): `/expand` (compactTools render flag), `/find`
(client-side transcript filter), `/todos` (extractTodos transcript
derivation), `/plan` (prompt-prefix composition mode), `/project` (client
selection state), `/agent` (client selection state), `/config` (env
resolution), `/discover` (static cheatsheet), `/theme` (render override),
`/pet` (sprite layer; note: no /pet command exists in TUI_COMMANDS at
all, the audit's earlier premise was wrong).

**TS-only permanently, administration boundary** (R27 stands): `/doctor`,
`/providers`, `/init`, `/agents`, `/hooks` (+ hook/hook-file writes),
`/login`, `/logout`, `/mcp`, `/conformance`, file-review family.

**Already covered in the rust client**: `/stats` is byte-equivalent to
`/cost` (usage panel), `/history` renders the same operations log as the
documents surface, `/models` rides the model picker wire catalog, `/find`
is the retained-window search.

What this means for the endgame: after the read-surface waves close, the
rust client reaches full operator-surface parity minus three analyzed
mutations and the administration boundary, which is the R32 definition
of done for criterion 1.

# R38 mutation analyses: retry, share, attest, 2026-12-02

The three remaining mutation surfaces from R37, analyzed for scheduling.

**/retry needs no wire protocol at all.** The TS implementation is pure
client-side orchestration over primitives the wire already carries
end-to-end: resolve the target seq (the last user event, or the numeric
argument), refuse while a run is active, `session.branch` with a fresh
idempotency key (already wired with exactly-once semantics, r23a/r28
waves), a confirmation overlay, then `prompt.submit` with its own fresh
key carrying the fixed retry prompt verbatim ("Respond to the preceding
user message. Inspect existing documents before making changes.").
Every safety property lives in the existing intents: the branch key is
exactly-once, the send key is exactly-once, the server is the authority
on run state. Two honest partial outcomes exist and both mirror TS
exactly: the branch can succeed while the operator abandons the
confirmation, leaving a valid empty branch session (visible in /sessions,
identical in TS); the confirmation applies and the server rejects the
send because recovery gates it, surfacing as an honest rejection notice.
Implementation is a slash action plus a small overlay state machine in
the client - no server change, no new wire types, no protocol version
bump. Cost: one focused client wave.

**/share is a variant of the export family, not a new mutation.** The TS
flow previews a redacted rendering of the transcript and writes a local
file only after operator confirmation. The r25 export wave already wires
server-side export with the verification gate, generated filenames,
wx+0600 discipline and no client-supplied path. The delta /share adds is
redaction (secret-shaped spans masked) and the preview step. Two honest
options exist: extend the export intent with a kind="share" variant whose
server-side pipeline redacts before writing (the review gate and file
discipline come free), or keep redaction client-local and write nothing
- but a client-local write violates the R25 decision that host filesystem
writes are server-authoritative. Recommendation: schedule as an export
variant wave after the read surfaces close; the server-side redaction
pipeline is the only new machinery and it is testable in isolation.

**/attest is its own boundary analysis, deferred by design.** The TS
surface calls `workbench.attest(sessionId)`, a server-computed signed
attestation document over the ledger. Wiring it means a new intent/result
pair and a decision about what an attestation document may carry on the
wire at all (the document is evidence FOR third parties, so its content
is the payload, unlike every other surface where content minimization
applies). The analysis is not hard but it is genuinely different: the
wire's content-minimization posture must be revisited explicitly for a
surface whose entire purpose is disclosure. Deferred until a real use
case asks for it; the honest path today is CLI-level attestation outside
the TUI.

Net scheduling consequence: of the three remaining mutations, only
/retry is cheap and it is cheap precisely because it reuses landed
machinery. It slots anywhere after r34 without dependency. /share waits
for the export-variant analysis, /attest waits for a use case.

# R39 diff-viewer payload decision, 2026-12-02

Investigated for wave scheduling: the TS /diff surface reads
`operation.before`/`operation.after` directly off workbench operations
(workspace.ts diffDetailLines, "[does not exist]" fallbacks), so full
before/after content EXISTS server-side - the r20 documents wave simply
does not carry it, by design: bounded unified diff previews (10 newest
operations, capped rows/bytes) ride the panel instead.

Two further findings shape the wave:

1. **The hunk staging flags are review cosmetics, not mutation input.**
   Reading the TS interaction flow end-to-end: j/k/space/a mutate the
   client-local DiffViewState (cursor, staged flags), and the only
   mutation reachable from the surface is `/undo ID`, which is
   per-OPERATION - a mutation the rust client already wires end-to-end
   since r23a, with the server-side drift-digest discipline. No TS path
   applies or reverts individual hunks. The rust /diff surface therefore
   needs no mutation machinery of its own at all.

2. **Full before/after content is large and lazy by nature.** Eagerly
   carrying full content for every open operation multiplies snapshot
   size by the workspace's churn - exactly what the r20 bounding decision
   exists to prevent. The r20 decision ("no new lazy protocol pair")
   covered the PREVIEW case, where a bounded eager projection is the
   correct shape. The interactive viewer is the opposite case: the
   operator explicitly asks for ONE operation's full transition, a
   point-query shaped exactly like transcript.page.

**Decision: the diff viewer rides a lazy request/response pair.**
`documents.diff` intent carrying the operation id; the server answers
with the full before/after for that one operation (bounded by the same
input caps the protocol already enforces, refusal honest when the
operation no longer exists). The panel list itself keeps riding the r20
projection; only the expanded viewer payload is lazy. This revises the
r20 laziness decision for exactly one case, named here rather than
silently inconsistent. Client-side hunk staging/cursor state stays
client-local review cosmetics, mirroring TS precisely.

# R40 share export-variant analysis, 2026-12-02

Deepening the R38 /share note against the actual TS pipeline
(workspace.ts prepareShare): redaction is a pure deterministic regex
pipeline - sanitizeText plus redactSecrets plus the Bearer/key-token
patterns - with no randomness, no server secret access, no state. The
share document itself is derived content: timestamps, roles, redacted
text; IDs, provider settings, tool payloads, usage frames and decision
tokens never enter it by construction.

The exactness question resolves cleanly. The operator confirms a preview;
the applied artifact must equal what was confirmed or the confirmation is
theatre. Because the pipeline is deterministic and the redaction rules
are portable regexes, a client-side preview over the wire transcript is
byte-exact whenever two conditions hold: the rule implementations match
exactly, and the input transcript matches exactly. The second condition
is the wire's existing truth discipline (the client either holds the full
snapshot or every granular event since). The first is a duplication the
boundary analysis must own honestly: the same regex pipeline implemented
in Rust and in the server's export path, pinned by shared fixture vectors
in both test suites so drift fails loudly on either side.

**Decision: /share wires as export kind "share" with server-side
redaction, client-side byte-exact preview.** The export intent gains
kind="share" (payload-identity binding covers it unchanged); the server
pipeline redacts before writing under the existing wx+0600 discipline.
The client renders the TS confirmation copy verbatim ("PREVIEW REDACTED
SESSION SHARE", the exclusion sentence, destination, "No network request
is made.", the last-4-events excerpt tail capped at 180 chars each) and
the operator-confirmed digest rides the intent exactly like the undo
wave's preview digest: the server recomputes the redacted document,
compares digests, and refuses drift rather than writing unreviewed
content. The fixture vectors pinning the regex pipeline in both languages
are the wave's load-bearing test artifact.

Cost note: the wave is heavier than /retry but lighter than undo was -
the machinery (digest confirmation, export discipline, idempotency) all
exists; the new surface is one export kind plus one confirmation overlay
plus the duplicated regex pipeline.

# R41 wave scheduling and batching decision, 2026-12-02

The remaining wave queue and its ordering rationale:

1. r35 /health, r36 /tools, r37 memory/context/policy/projects - server
   read surfaces, ordered by operator value. r37 carries the session.create
   project/agent protocol extension (additive optional fields, no version
   bump) because the TS start() positional arguments project+agent have no
   wire representation today; without it the rust composer would silently
   ignore the operator's /project and /agent selections.
2. r38 /retry, r39 /diff viewer, r40 /share - the mutation surface
   remainder. r38 is thin client-side orchestration over the already-wired
   session.branch intent. r39 carries the one sanctioned lazy
   request/response pair (documents.diff) per R39. r40 is an export-kind
   addition to the r25 machinery.
3. r41 last: the client-local batch, merged from two originally separate
   waves (todos/expand plus the sessions browser, /status rows and
   approval risk badges) because they share exactly the same ownership
   set of rust-client-only files - no server or protocol files - and one
   agent run plus one battery covers them at half the cycle cost. Merging
   rule of thumb: waves sharing the full file set AND requiring no wire
   changes batch safely; anything touching the server stays serialized.

# R42 r39/r40 batching assessment, 2026-12-02

Whether r39 (diff viewer, Myers port plus the lazy documents.diff pair)
and r40 (share export variant) should batch into one wave: no. They share
the wave file set, so batching cannot parallelize anything - it only
enlarges one agent run. r39 alone carries the Myers port, the new lazy
pair and the interactive viewer; compounding it with the export-variant
surface multiplies the failure surface of a single verification cycle.
The r41 batching precedent applies only to waves whose surfaces are
small and purely presentational. r39 and r40 stay separate and ordered
r39 first: the viewer is the higher operator value and r40's preview
discipline reuses patterns the diff viewer exercises.

# R43 definitive slash-command parity inventory, 2026-12-02

A full comparison of the TS command registry (69 commands) against the rust
client after r37, classified per the R27 operator/administration boundary.

## Genuine operator gaps, ordered into waves

**Wire surfaces** (need server data the client cannot compute):
- `/models` model picker - needs the wire model catalog (exists, wired in
  r14) plus a selection intent. The TS picker is interactive; the wire
  surface question is whether selection is client-local or server state
  (check: model choice affects the NEXT prompt, session-level).
- `/approve` `/deny` with explicit hold id + reason - approval.decide intent
  exists on the wire; rust only has the a/d first-pending binding. The slash
  forms are operator ergonomics, client-local orchestration over the
  existing intent.
- `/history` per-document operations listing - the r20 documents wire panel
  carries operations already; this is a client-local projection of it.
- `/learned` mined ledger rules - reads the verified chain only; the wire
  ledger surface (r19) carries chains. Rule mining (mineLearnedRules) is a
  client port or a server surface question - DECISION NEEDED: mining in
  rust duplicates the chain semantics; a wire surface keeps one truth.
  Leaning wire: the rules affect operator trust decisions.
- `/harness scores` - measureBoard over verifiedScoreCases(proofs): ledger-
  derived, same mining question as /learned. The rest of /harness is admin.

**Client-local** (r41 batch additions):
- `/find` full-text transcript search: client-local filter of session
  events, no wire.
- `/expand` already in r41.
- `/keybindings` interactive binding inspector: client-local, rust bindings
  are static compile-time so the list can be generated.
- `/theme` client-local render settings (terminal themes are client-owned
  per the r21 split).
- `/pet` display decoration, client-local, low priority but trivial.
- `/vim` `/output-style` `/terminal-setup`: TS REFUSES them with guidance;
  rust should mirror the refusal verbatim rather than implement.

## TS-only permanently (administration boundary)
doctor, init, login, logout, connect, discover, providers, conformance,
hooks/hook, mcp, config detail, sources, role (provider machinery), stats
redirect (usage covers), agents administration (the /agent picker part is
covered by the r37 sessionCreateInput catalog + /retry argument), subagent
verify/cancel (verifySubagent is workbench mutation machinery tied to the
spawn architecture - out of the strangler scope unless a use case appears),
attest (R38 deferred).

## Plan impact
- /models picker wire surface: NEW WAVE needed (r42?) - the picker is the
  most-used missing operator surface.
- /approve /deny /history: fold into the r41 client-local batch.
- /learned /harness-scores: mining question decision BEFORE scheduling;
  if wire, one more small wave; if client port, r41 batch.

# R43 refinement: model picker gap is narrower than first read, 2026-12-02

The rust client already HAS the model picker (render::ModelPicker,
main.rs ~2780) covering the default-for-next-sessions choice client-locally
over the r14 wire catalog. What is missing is only the TS session-scoped
override: workbench.selectSessionModel (session-scoped temporary model,
refuses while the session is running/queued/recovery-blocked). That makes
the model wave small: one session.model.select intent with the settle
discipline, honest refusals mirroring the TS verbatim errors, plus the
picker gaining session scope when opened inside an active session.

# R44 expand-mode audit (for the r41 wave agent, verified 2026-12-02)

TS `/expand` sets toolActivityMode to "expanded" (one direction only: no
collapse command exists; the mode cycles compact/details/expanded through
Ctrl+O per the status hint "Activity {mode} · Ctrl+O cycle"). The mode
changes rendering in exactly these places (workspace.ts):
1. reasoning blocks: expanded means unbounded reasoning rows, otherwise
   bounded (expandedReasoning at ~12221).
2. tool rows: compact renders compactToolText (one line), details/expanded
   render the detail record via activityMode-parametrized renderBlock
   (~12347-12356).
3. non-error truncation depth: compact caps non-error rows at 4 lines
   (~12347), details/expanded uncapped.

Rust state today: render.rs colors tool rows but has NO mode machinery at
all - tool rows render at one fixed depth. The r41 implementation therefore
needs the three-mode state machine itself (client-local, cycling key +
/expand setting expanded exactly like TS), not just a command. Verify
whether the rust transcript currently matches TS-details depth most closely
(it should, details is the TS default) and mirror that as the default.

# R45 server-side transcript trimming discovery, 2026-12-02

WORKBENCH_VIEW_MAX_EVENT_BYTES = 1 MiB (workbench/src/index.ts:462): the
workbench trims session events by cumulative serialized bytes, oldest
first, always keeping at least the latest event. Consequences the
migration must internalize:

1. The TS TUI's own data is trimmed: /share, /find, and every client-side
   derivation in TS already operate on a window, and no TS surface names
   that fact. Where the rust client surfaces the window honestly (the
   r40 share overlay line, the r41 search-count honesty), that is a
   deliberate improvement, recorded here so the final report does not
   mistake it for a parity break.
2. The wire transcript and server-side exports read the same trimmed
   view, so digest-confirmed payloads cohere automatically - the wire did
   not introduce a new retention boundary, it inherited one.
3. The rust client's additional 2000-row display window is a second,
   smaller boundary, honest through hasMore/nextBeforeSeq. Surfaces that
   need the full trimmed view page it in deliberately (share assembly,
   search correctness), never silently.

# R46 plan/accept mode inventory, 2026-12-02

/plan and the mode cycle are client-local ergonomics verified against TS:
- Three modes (normal/accept/plan, TUI_MODES ~674), persisted in the local
  draft, toggled through a configurable "toggle-plan" shortcut or /plan.
- Plan mode's ONLY behavioral effect is a prompt prefix composed
  client-side before send: "Plan only. Describe the steps and the
  documents that would change. Do not request state changing tools yet."
- Accept mode is currently NOTICE-ONLY in TS: "Shorter edit keys" is
  announced but no consumer of this.mode === "accept" exists beyond the
  notices themselves (verified by exhaustive grep 2026-12-02). It is a
  stub mode advertising a future feature.
Classification: client-local, belongs in the r43 cleanup wave scope if at
all. Honest implementation: /plan plus the prefixing machinery exactly;
the accept mode either implements the same notice-only stub (parity of
inertia) or is omitted with the divergence recorded. Recommend
implementing normal/plan only and recording accept as a TS stub not
worth mirroring - a notice advertising behavior nothing performs is a
lie in both directions.
- `/revoke-agent` agent security surface: revokes a local agent identity
  across workspaces with confirmation. The health wave (r35) already
  surfaces revoked agents as fail rows; the revocation ACTION is the
  operator's response path to a compromised identity - security-critical
  operator surface, not administration. MISSING from the wave queue:
  needs wire mutation support (workbench revocation state lives
  server-side). NEW WAVE candidate after r42, small: intent + refusal
  strings + confirmation overlay, mirroring the undo/retry mutation
  pattern exactly.

# R47 revoke-agent reclassification, superseding the R32 line, 2026-12-02

R32 listed revoke-agent among TS-only administration surfaces. Evidence
gathered during the health wave (r35) supersedes that line:

1. The r35 health surface renders revoked agents as genuine fail rows in
   the operator's health panel - the revocation state is OPERATOR-visible
   security truth, and the operator looking at a compromised identity has
   no response path if revocation stays TS-only. A read surface showing a
   fire alarm with no extinguisher is half a surface.
2. The revocation is local-workbench-scoped by design ("This does not
   revoke the agent on any other node"), not fleet administration: it is
   the same operational scope as undo or settings writes, which the wire
   already carries. The administration boundary (R27) covers cross-node
   and configuration machinery, not per-workbench operator responses.
3. The mutation machinery is small and precedented: one intent, the
   settled-refusal discipline, signed workspace evidence appended through
   the existing commit path. Nothing about it requires the TS frontend's
   in-process position.

revoke-agent is therefore wave r44, queued after r42. Fleet-wide revoke
remains impossible for the reason TS states (no node inventory or
acknowledgement barrier) and stays out of scope permanently.

# R48 attest disposition, decision record, 2026-12-02

/attest was examined during the endgame inventory. Verdict: DEFERRED, no
wave scheduled. The command's purpose is producing signed attestation
evidence for a session's provenance chain; no operator use case exists
for driving it interactively from the TUI - attestation consumers are
audit tooling and downstream verifiers that read the ledger directly,
not an operator mid-conversation. If a concrete use case appears, the
wave is small: one intent, settled-refusal discipline, evidence append
through the existing commit path. Until then the TS surface remains the
only path, exactly like the administration boundary surfaces, and the
rust client refuses it with the standard honest notice.

# R49 learned-rules wire decision, 2026-12-02

The r43 implementation wave verified the mining premise against the wire:
TuiLedgerRecord carries {id, seq, hash, status, reason} and the transport
tests pin that record bodies never cross the wire, while mineLearnedRules
and measureBoard read decision/tool/klass/attribution out of the signed
body. Client-side mining is therefore impossible without duplicating chain
semantics the wire deliberately withholds, and the R43 inventory already
leaned wire for exactly this reason. DECISION: /learned and /harness scores
are deferred out of r43; the correct shape is a small server-mined wire
surface (rules/scores computed server-side over the verified chain, riding
the snapshot with revision-keyed caching like every other expensive
surface, unmeasured rows printing unmeasured). Queued as a future briefed
wave after r44. The /harness-scores row surface shares the proofs input
and dies with the same decision.

# R50 reconnect/backpressure analysis (r22 scoping decision, 2026-12-02)

## What the rust client does today

The client exits when the transport server dies: the stdio pipe closes,
the read loop ends, the process quits. There is no reconnect logic, no
backpressure signal, and no respawn. This matches the TS frontend's own
behavior shape (the workbench is in-process there, so death means death).

## What a wire-level reconnect would mean

The transport protocol is newline-delimited JSON over stdio pipes. The
server holds ALL state; the client is a projection. A reconnect that
re-runs the handshake gets a fresh full snapshot, so state recovery is
structurally trivial: the protocol is already rebuildable from one
snapshot plus subsequent events. The hard parts are not wire-shaped:

1. WHO respawns the server: the client process spawned it as a child.
   When the child dies, the client can respawn it, but the workbench state
   (sessions, running turns) lives in the server process memory and dies
   with it. A respawned server is a FRESH workbench: sessions gone, runs
   dead. Recovery is therefore not "reconnect" but "restart with an empty
   world". The honest operator story for that is the TS behavior: the TUI
   exits, the operator restarts it, the workbench reloads durable state
   (ledger, documents) from disk.
2. Backpressure: the pipe is already lossless and ordered; if the client
   is slow, the server's publish loop is synchronous and never queues
   unboundedly because each publish is a full or incremental frame. There
   is no evidence of a backpressure defect today. Byte-budget trimming of
   the transcript is already the designed answer to unbounded growth.
3. Durable state coverage: workspace documents/ledger survive restart
   (on disk). Session transcripts do NOT - a restart loses them. The
   strangler migration inherits this from the TS architecture; changing
   it is a product decision (session persistence), not a wire surface.

## Decision

r22 descopes to a written policy (this section): the rust client keeps
exit-on-death, the wire needs no reconnect surface, and the respawn
question belongs to the workspace-runner level IF the product ever wants
session durability. The protocol's snapshot-rebuildable design already
guarantees correctness for any future reconnect: a fresh snapshot after
reconnect is a complete state, never a delta puzzle. No wire wave needed.
If a future wave implements respawn, it is client-local process
management plus one reconnect handshake, both outside the wire boundary.

# R51 mutation-wave inventory resolution (r23 family, 2026-12-02)

## What remains mutating after r44

1. Settings writes. The TS TUI writes them through the interactive viewer
   editor: workspace.ts calls workbench.patchHarnessSettings({key: value})
   after validating on/off for refinementEnabled and numeric keys against
   HARNESS_SETTINGS. Server-side harnessSettingsPatch already validates by
   name, clamps into range, and refuses unknown keys verbatim. Workbench
   method: patchHarnessSettings(body) -> resolved HarnessSettings.
   Wire shape needed: settings.patch intent + idempotency (convergent like
   settings writes are: same key+value is naturally idempotent, so the
   completion cache mirrors session.model.select's discipline rather than
   the undo/compaction acceptance cache). Approval: NOT needed - harness
   settings are operator preferences about the harness's own behavior,
   non-destructive, reversible by writing again. No approval gate in TS
   either (the mutation applies immediately). r23a candidate, depends on
   r21 (the viewer must exist before the editor).
2. Provider operations (connect/disconnect/configure/import). These are
   administration surface per the R27 boundary decision - TS-only
   permanently, the rust client is never the administration surface.
   /login /connect /logout /providers already refuse verbatim in the rust
   client as of r43. NO wire wave ever; recorded here so the queue does
   not re-litigate it.
3. Undo intents: DONE (r23a-c family in the original numbering landed as
   the undo wire waves earlier).

## Conclusion

The mutation-wave family shrinks to ONE remaining wave: settings writes,
queued as the wave after r21. With that landed plus r44+r46, operator
surface parity per R32 criterion 1 is COMPLETE. Everything else mutating
is administration and stays TS-only by design.


## r22 reconnect decision (resolved 2026-12-04)

The original audit listed "reconnect/backpressure policy" as an open wire
surface. Resolution: the reconnect half is vacuous for this topology, and the
backpressure half landed as r22b (bounded write queue, streamDebt accounting).

The transport is in-process pipes: the CLI hosts the workbench and spawns the
rust client as a child over stdio. There is no server to reconnect to that
outlives the client host - if the workbench dies, the CLI process itself is
gone and the rust child exits on closed pipes, which is the correct and only
honest behavior. A network-style reconnect policy would describe a topology
the product does not have.

Respawn-after-crash is a workspace-runner-level concern, not a wire surface,
and even there the value is negative: a crashed workbench cannot honour the
session's trust invariants (approvals in flight, ledger signing continuity),
so silently resurrecting it would fabricate continuity that never existed.
The operator restarting `nomo tui` is the honest recovery path, and the
session resumes from persisted state.

What remains true: the client exits when the pipes close, and that is correct.
No further work is queued under r22.


## r47 stream-render pinning (measured 2026-12-08)

The wire contract itself is not in question here: `message.delta`,
`reasoning.delta` and `message.completed` transcript events are exactly the
stream model the TypeScript reference renders from, and the fixture proves
all three cross provider, workbench and wire intact. What the omp pinning
driver `scripts/rust-tui-pty/r47_verify.py` measured is purely a
client-side render defect in the pi-owned crate, recorded as CR-7 in
`.nomo/TUI-OWNERSHIP.md`: delta fragments persist as transcript rows next
to the completion (one answer renders twice, counts 2/2 against the
TS-correct 1/1), and reasoning rows render as ordinary answer text with no
`~ thinking` block. No wire change is queued or needed; the fix is
crate-internal (drop or collapse delta rows into a transient partial,
label the reasoning block) and the driver is the green-pin for it.
