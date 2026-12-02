# Wire reactivity adaptation plan (prepared, not implemented), 2026-12-02

## The problem waiting for us
Pi's in-flight workbench surgery deletes `Workbench.subscribe` with no
replacement event surface visible yet. The transport server couples
reactivity at exactly one point: `app.subscribe(publish)` at line 2380 —
every snapshot/stream emission originates there (the other 15 publish()
calls are direct consequences of intents: undo completion, refresh
completion, recovery outcomes — those need no subscription).

## Adaptation options in preference order

1. **Pi exposes a replacement event surface** (most likely outcome once
   his refactor converges — watch for `on`/`watch`/`events`/`notify` in
   the final index.ts). Adaptation: one-line shape change at the single
   subscribe call site plus the TuiTransportWorkbench structural type at
   line 71. Cost: trivial.

2. **Polling fallback** (only if pi ships genuinely no signal): the
   snapshot republish discipline already computes per-surface JSON
   comparisons — a bounded-interval poll (200-500ms) reusing exactly that
   machinery converges correctly with zero protocol change. Cost: latency
   regression on streaming output (transcript chunks arrive in poll
   quanta instead of instantly). This is a degradation, not a correctness
   issue: honest absence means a late surface is never a wrong surface.
   Reject timer-based reactivity in favor of it ONLY after confirming pi's
   final surface has no signal.

3. **Structural inversion** (worst case, do not do preemptively): the
   transport server owns publish triggers for every mutation it handles;
   the ONLY producer of un-observed state is model streaming inside the
   provider path. If pi's refactor moves streaming to explicit async
   iteration consumed by the caller, the server could drive publishes off
   the streaming loop itself. Requires understanding pi's final streaming
   architecture.

## What NOT to do
- Do not patch the dirty tree: pi's mid-flight state is not a contract.
- Do not preemptively implement polling: it concedes latency before
  knowing whether concession is needed.
- Do not touch files pi owns mid-flight.

## Verification when adaptation happens
Transport suite 61/61 must pass against the FINAL pi workbench (the tests
exercise streaming reactivity end to end — they are the exact detector of
this coupling), plus tsc exit 0, plus the full PTY battery.
