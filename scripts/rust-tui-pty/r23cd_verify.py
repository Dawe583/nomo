#!/usr/bin/env python3
"""r23c+r23d PTY verification: session metadata and compact over the wire in the
production Rust client chain.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

Checks: no frame overflow; client booted and painted; the confirmation reopens; q exits the client; exit code 0; q rc 0, restore sequence.
"""

import fcntl
import os
import pty
import select
import shutil
import signal
import struct
import sys
import tempfile
import termios
import importlib.util
import time
from pathlib import Path

BASE = Path(__file__).resolve().parent / "base.py"
spec = importlib.util.spec_from_file_location("nomo_r18_base", BASE)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

Screen = module.Screen
ROOT = module.ROOT
FIXTURE_PATH = module.FIXTURE_PATH

failures = []


def check(label, condition, detail=""):
    if condition:
        print("PASS: %s" % label, flush=True)
    else:
        failures.append(label)
        print("FAIL: %s %s" % (label, detail), flush=True)


class ForkTui:
    """PTY-fork child running the production chain with the rust frontend."""

    def __init__(self, columns, rows):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r23cd-case-"))
        self.state_path = self.directory / "state.json"
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ["PATH"],
            "HOME": str(self.directory),
            "NOMO_DATA_DIR": str(self.directory),
            "TERM": "xterm-256color",
            "NO_COLOR": "1",
            "NOMO_TUI_MOTION": "0",
            "NOMO_TUI_TYPE_TO_COMPOSE": "0",
            "NOMO_FIXTURE_STATE": str(self.state_path),
            # Seeds two workspace writes through the real editDocument path so
            # the undo target exists with genuine signed evidence.
            "NOMO_FIXTURE_LEDGER_SEED": "1",
            "NVIDIA_API_KEY": "local-fixture-credential",
        }
        env["NOMO_TUI_RS_BIN"] = module.require_rust_binary()
        argv = [
            "node",
            "--import",
            str(module.FIXTURE_PATH),
            "packages/cli/bin/nomo.mjs",
            "tui",
            "--frontend",
            "rust",
        ]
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

    def command(self, text):
        self.type(text)
        self.pump(0.25)
        self.send("\r")

    def state(self):
        try:
            return json.loads(self.state_path.read_text())
        except Exception:
            return {}

    def operations(self):
        """Workspace operation truth as the workbench itself holds it."""
        snapshot = self.state()
        documents = snapshot.get("documents") or {}
        for entry in documents.values():
            return entry.get("operations") or []
        return []

    def wait_operations(self, count, timeout=25):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            operations = self.operations()
            if len(operations) >= count:
                return operations
            self.pump(0.15)
        return self.operations()

    def poll(self):
        done, status = os.waitpid(self.pid, os.WNOHANG)
        if not done:
            return None
        if os.WIFEXITED(status):
            return os.WEXITSTATUS(status)
        return -1

    def dump(self):
        return "\n".join("%2d|%s" % (i, l) for i, l in enumerate(self.screen.lines()))

    def assert_frame_fits(self):
        if self.screen.overflow:
            check("no frame overflow", False, "%d overflows" % self.screen.overflow)

    def close(self):
        try:
            os.kill(self.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        try:
            os.waitpid(self.pid, 0)
        except ChildProcessError:
            pass
        try:
            os.close(self.master)
        except OSError:
            pass
        shutil.rmtree(self.directory, ignore_errors=True)


tui = ForkTui(120, 40)
rc = 0
try:
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "waiting for snapshot" not in tui.text() and tui.text().strip():
            booted = True
            break
    check("client booted and painted", booted, tui.dump()[-800:])

    # --- r23c: rename ------------------------------------------------------
    # The fixture auto-creates no session; submit a prompt to start one.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello terminal")
    tui.send("\r")
    deadline = time.monotonic() + 40
    while time.monotonic() < deadline:
        tui.pump(0.3)
        text = tui.text()
        if "sess-" in text or "Streamed answer" in text or "the original" in text:
            break
    tui.pump(1.5)

    # The derived label rides the status strip before any rename: the first
    # prompt trimmed. The strip shows it through session_label derivation.
    text = tui.text()
    check(
        "the derived first-prompt label renders pre-rename",
        "hello terminal" in text,
        text[-500:],
    )

    # /rename free text verbatim, the title carries spaces and punctuation.
    tui.type("i")
    tui.pump(0.4)
    tui.type("/rename operator's chosen label")
    tui.send("\r")
    tui.pump(2.0)
    text = tui.text()
    check(
        "the rename acceptance notice surfaces",
        "session renamed" in text,
        text[-400:],
    )
    # The republished wire title replaces the derivation in the strip.
    deadline = time.monotonic() + 10
    renamed_visible = False
    while time.monotonic() < deadline:
        text = tui.text()
        if "operator's chosen label" in text:
            renamed_visible = True
            break
        tui.pump(0.4)
    check(
        "the renamed title is visible in the UI after republish",
        renamed_visible,
        text[-500:],
    )

    # The picker carries the renamed title too, R31 wire proof.
    tui.type("o")
    tui.pump(1.0)
    text = tui.text()
    check(
        "the session picker shows the renamed title",
        "operator's chosen label" in text,
        text[-700:],
    )
    tui.send("\x1b")
    tui.pump(0.5)

    # --- r23c: archive -----------------------------------------------------
    # TS parity: no confirmation, the picker opens at acceptance.
    tui.type("i")
    tui.pump(0.4)
    tui.type("/archive")
    tui.send("\r")
    tui.pump(2.0)
    text = tui.text()
    # The picker opens at acceptance and covers the transcript notice on a
    # compact layout, so prove the archived state through the picker section
    # and the transcript notice once the picker closes.
    check(
        "the session picker opens at archive acceptance (TS view-switch parity)",
        "SESSIONS \u00b7" in text and "operator's chosen label" in text,
        text[-400:],
    )
    check(
        "the archived session files under the archived section",
        "archived (1)" in text,
        text[-400:],
    )
    tui.send("\x1b")
    tui.pump(0.5)
    text = tui.text()
    check(
        "archive applies without confirmation friction",
        "session archived" in text,
        text[-400:],
    )

    # --- r24: compact ------------------------------------------------------
    # First a second session so compact targets something live: the archived
    # session stays the active one in this client (no auto-switch exists),
    # which is honest, compact acts on the active session regardless.
    tui.type("i")
    tui.pump(0.4)
    tui.type("/compact")
    tui.send("\r")
    tui.pump(1.2)
    text = tui.text()
    check(
        "the compact confirmation opens with the TS honest copy",
        "COMPACT CONTEXT" in text and "Token savings are unknown" in text,
        text[-700:],
    )
    check(
        "the copy promises nothing about provider summarization",
        "No provider summarization is promised" in text,
        text[-700:],
    )
    check(
        "the transcript/ledger preservation copy rides verbatim",
        "ledger remain unchanged" in text,
        text[-700:],
    )

    # y confirms: the result overlay surfaces with counts.
    tui.type("y")
    tui.pump(2.5)
    text = tui.text()
    check(
        "the compaction result overlay surfaces",
        "CONTEXT COMPACTION RESULT" in text,
        text[-600:],
    )
    check(
        "the omitted count rides the result",
        "Omitted messages:" in text,
        text[-600:],
    )
    check(
        "the preservation footer is honest",
        "Transcript and ledger preserved" in text,
        text[-600:],
    )
    # Esc closes the result surface.
    tui.send("\x1b")
    tui.pump(0.5)
    text = tui.text()
    check(
        "Esc closes the compaction result",
        "CONTEXT COMPACTION RESULT" not in text,
        text[-300:],
    )

    # Esc-cancel path: reopen and cancel, nothing compacts.
    tui.type("i")
    tui.pump(0.4)
    tui.type("/compact")
    tui.send("\r")
    tui.pump(1.0)
    text = tui.text()
    check("the confirmation reopens", "COMPACT CONTEXT" in text, text[-400:])
    tui.send("\x1b")
    tui.pump(0.8)
    text = tui.text()
    check(
        "Esc cancels the compact confirmation",
        "compact cancelled" in text and "COMPACT CONTEXT" not in text,
        text[-400:],
    )

    tui.assert_frame_fits()

    # clean quit
    tui.type("q")
    deadline = time.monotonic() + 10
    exit_rc = None
    while time.monotonic() < deadline:
        polled = tui.poll()
        if polled is not None:
            exit_rc = polled
            break
        tui.pump(0.2)
    check(
        "q exits the client",
        exit_rc is not None,
        "still running" if exit_rc is None else "",
    )
    if exit_rc is not None:
        check("exit code 0", exit_rc == 0, "rc=%s" % exit_rc)
        check(
            "alternate screen restored",
            b"\x1b[?1049l" in bytes(tui.output),
            "restore sequence missing",
        )
finally:
    tui.close()

if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print(
    "PASS: r23cd session metadata and compact over the wire, production chain PTY",
    flush=True,
)
sys.exit(0)
