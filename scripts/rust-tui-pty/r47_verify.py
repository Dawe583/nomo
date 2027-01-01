#!/usr/bin/env python3
"""r47 PTY verification: streamed-answer duplication and reasoning-channel
pinning in the production Rust client chain.

The TypeScript reference render (packages/cli/src/tui/workspace.ts) treats
`message.delta` transcript events as a transient partial preview: the
operator watches the answer accumulate live, but the moment `message.completed`
lands the partial is discarded and exactly ONE persistent assistant row
carries the full answer. `reasoning.delta` events accumulate into a bounded,
labeled `~ thinking` block ahead of the answer, never into answer text.

This driver pins both contracts against the rust frontend:

1. Count-duplication pin. A default fixture turn streams three content
   deltas ("Streamed " / "answer " / "arrived.") ahead of one completion.
   In the settled final frame the string "Streamed" must appear in exactly
   one screen line. Persistent fragment rows left over from the deltas -
   the duplication the TypeScript client never retains - push the count
   past one.

2. Reasoning pin. A THINKSTREAM fixture turn streams two provider-native
   reasoning deltas ahead of a one-line answer. The settled frame must
   carry the "~ thinking" label, the reasoning text must be visible (the
   sanity half: it proves the reasoning genuinely crossed provider,
   workbench and wire, so a missing label is a renderer defect and never
   a fixture artifact), and the completed answer renders exactly once.

The driver is a pin, not a gate: against the current crate it is expected
to go red, and the measured counts are the CR-7 evidence. The crate itself
is pi-owned; nothing here edits packages/tui-rs.
"""
import fcntl
import importlib.util
import os
import pty
import select
import shutil
import signal
import struct
import sys
import tempfile
import termios
import time
from pathlib import Path

BASE = Path(__file__).resolve().parent / "base.py"
spec = importlib.util.spec_from_file_location("nomo_r47_base", BASE)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
Screen = module.Screen
ROOT = module.ROOT

failures = []


def check(label, condition, detail=""):
    if condition:
        print("PASS: %s" % label, flush=True)
    else:
        failures.append(label)
        print("FAIL: %s %s" % (label, detail), flush=True)


def count_lines_with(text, needle):
    return sum(1 for line in text.splitlines() if needle in line)


class ForkTui:
    """PTY-fork child running the production chain with the rust frontend."""

    def __init__(self, columns, rows):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r47-case-"))
        self.state_path = self.directory / "state.json"
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": str(self.directory),
            "TERM": "xterm-256color",
            "NO_COLOR": "1",
            "NOMO_TUI_MOTION": "0",
            "NOMO_TUI_TYPE_TO_COMPOSE": "0",
            "NOMO_DATA_DIR": str(self.directory / "data"),
            "NOMO_FIXTURE_STATE": str(self.state_path),
            "NVIDIA_API_KEY": "local-fixture-credential",
        }
        env["NOMO_TUI_RS_BIN"] = module.require_rust_binary()
        argv = ["node", "--import", str(module.FIXTURE_PATH),
                "packages/cli/bin/nomo.mjs", "tui", "--frontend", "rust"]
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(str(ROOT))
            os.execvpe(argv[0], argv, env)
        self.pid = pid
        self.master = fd
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))
        os.kill(pid, signal.SIGWINCH)

    def pump(self, seconds=0.2):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if not select.select([self.master], [], [], 0.02)[0]:
                continue
            try:
                chunk = os.read(self.master, 65536)
            except OSError:
                return
            if not chunk:
                return
            self.output.extend(chunk)
            self.screen.feed(chunk)

    def text(self):
        return self.screen.text()

    def send(self, data):
        os.write(self.master, data if isinstance(data, bytes) else data.encode())

    def type(self, text):
        self.send(text)

    def dump(self):
        return bytes(self.output).decode("utf-8", "replace")

    def close(self):
        try:
            os.kill(self.pid, signal.SIGHUP)
        except OSError:
            pass
        try:
            os.close(self.master)
        except OSError:
            pass
        shutil.rmtree(self.directory, ignore_errors=True)


def wait_for_text(tui, needle, seconds=30):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if needle in tui.text() or needle in tui.dump():
            return True
    return False


tui = ForkTui(120, 40)
try:
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "waiting for snapshot" not in tui.text() and tui.text().strip():
            booted = True
            break
    check("client booted and painted", booted, tui.dump()[-800:])

    # ------------------------------------------------------------------
    # Pin 1: one completion, one persistent answer row.
    # The fixture default streams "Streamed " + "answer " + "arrived." at
    # 700 ms gaps, so each fragment flushes as its own message.delta event
    # before message.completed carries the full "Streamed answer arrived."
    # The prompt itself avoids every measured substring.
    # ------------------------------------------------------------------
    tui.type("i")
    tui.pump(0.4)
    tui.type("count the rows of this reply please")
    tui.pump(0.3)
    tui.send("\r")
    completed = wait_for_text(tui, "Streamed answer arrived.", seconds=30)
    check("the first turn completes end to end", completed, tui.dump()[-400:])
    # Settle: the completion frame must be the measured one, never a frame
    # that still carries the transient partial preview mid-flight.
    tui.pump(2.0)
    frame = tui.text()
    streamed_rows = count_lines_with(frame, "Streamed")
    arrived_rows = count_lines_with(frame, "arrived")
    check(
        "no persistent delta fragments: exactly one screen row carries the answer",
        streamed_rows == 1 and arrived_rows == 1,
        "streamed_rows=%d arrived_rows=%d (TS-correct: 1/1; duplication leaves "
        "fragment rows from message.delta events next to the completion)\n%s"
        % (streamed_rows, arrived_rows, frame[-1200:]),
    )

    # ------------------------------------------------------------------
    # Pin 2: reasoning is a labeled thinking block, never answer text.
    # ------------------------------------------------------------------
    tui.type("i")
    tui.pump(0.4)
    tui.type("THINKSTREAM pin the reasoning channel")
    tui.pump(0.3)
    tui.send("\r")
    reasoned = wait_for_text(tui, "Reasoned answer complete.", seconds=30)
    check("the reasoning turn completes end to end", reasoned, tui.dump()[-400:])
    tui.pump(2.0)
    frame = tui.text()
    reasoning_visible = "deciding how to pin the stream" in frame
    check(
        "the reasoning text genuinely crossed provider, workbench and wire",
        reasoning_visible,
        "reasoning text absent everywhere - the pin cannot tell a renderer "
        "defect from a fixture artifact\n%s" % frame[-1200:],
    )
    check(
        "the reasoning renders inside a labeled thinking block",
        "~ thinking" in frame,
        'no "~ thinking" label in the settled frame; reasoning rows render '
        "as ordinary answer text instead\n%s" % frame[-1200:],
    )
    answer_rows = count_lines_with(frame, "Reasoned answer complete")
    check(
        "the reasoned answer completes exactly once",
        answer_rows == 1,
        "answer_rows=%d (TS-correct: 1)\n%s" % (answer_rows, frame[-1200:]),
    )

    # Clean quit.
    tui.type("q")
    tui.pump(0.8)
    deadlined = time.monotonic() + 6
    exited = False
    while time.monotonic() < deadlined:
        done, status = os.waitpid(tui.pid, os.WNOHANG)
        if done == tui.pid:
            exited = True
            check("q exits with status 0",
                  os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0,
                  "status=%s" % status)
            break
        tui.pump(0.3)
    if not exited:
        check("q exits the client", False, "still running")
finally:
    tui.close()

print()
if failures:
    print("FAILED: %d check(s)" % len(failures), flush=True)
    sys.exit(1)
print("ALL PASS", flush=True)
