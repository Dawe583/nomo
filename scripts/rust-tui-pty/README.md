# Rust TUI PTY verification harness

Production-chain verification for the Rust TUI client: the real chain is
booted (`node --import fixture.mjs packages/cli/bin/nomo.mjs tui --frontend
rust`) inside a PTY fork, driven with keystrokes, and the reconstructed
terminal screen is asserted against truth the fixture probe reports.

## Layout

- `base.py` — shared harness: VT100 screen reconstruction, the fixture module
  source (provider stub, probe state file, ledger seeding through the real
  `editDocument` path), boot helpers. `ROOT` derives from the file location.
- `rNN_verify.py` — one driver per migration wave. Each boots the chain,
  exercises the wave's surface, compares what the screen shows against the
  probe's ground truth, and checks the exit path (`q`, exit code 0, the
  alternate-screen restore sequence).

## Running

```
python3 scripts/rust-tui-pty/r22b_verify.py
```

A driver exits non-zero and prints every failed check on failure. Pass prints
one PASS line per check and a final `PASS: <wave>` line.

## Discipline

- `pty.fork()` is mandatory: `subprocess` with `start_new_session` alone
  yields no controlling terminal on macOS, and the client opens `/dev/tty`.
- The fixture carries `usage` on its finish chunk so the usage surface has
  measured numbers; `NOMO_FIXTURE_LEDGER_SEED=1` seeds workspace writes
  through the real `editDocument` path so ledger and documents surfaces have
  genuine signed records.
- Assertions compare against probe truth, never against hardcoded strings
  the implementation could echo — a panel that prints the right shape with
  wrong content must fail.
- Known harness limit: when node is the posix session leader (which every
  PTY arrangement here produces), killing the server delivers SIGHUP to the
  foreground process group before stdin EOF propagates, so the server-death
  exit path cannot be driven through the full chain. `r22b_eof_verify.py`
  covers that path by closing the client's stdin directly. See the R25
  correction note in `docs/plans/2026-11-26-tui-protocol-boundary.md`.

## History

Created in `/tmp` during waves r18-r22b as throwaway verification; moved
into the repository on 2026-12-01 because it became the acceptance gate for
every migration wave and `/tmp` does not survive restarts.
