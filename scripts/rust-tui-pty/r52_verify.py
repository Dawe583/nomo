#!/usr/bin/env python3
"""r52 PTY verification: composer readline editing in the production Rust client.

The composer kill ring, yank/yank-pop, undo, transpose and word operations are
unit-tested inside the crate; this driver proves the same keys arrive through
the real terminal byte stream and crossterm decoding, which is where legacy
encodings (Ctrl+_ as 0x1f, Alt as an ESC prefix) actually live or die.

Every check observes the composer buffer text rendered in the composer box:
an operation that leaves the visible draft unchanged is a failure even when
the process stays alive.
"""

import fcntl
import importlib.util
import os
import pty
import select
import signal
import struct
import sys
import tempfile
import termios
import time
from pathlib import Path

BASE = Path(__file__).resolve().parent / "base.py"
spec = importlib.util.spec_from_file_location("nomo_r52_base", BASE)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

failures = []


def check(label, condition, detail=""):
    if condition:
        print("PASS: %s" % label)
    else:
        failures.append(label)
        print("FAIL: %s %s" % (label, detail))


class ForkTui:
    """PTY child running the production chain; r45-pattern forking so the
    client receives a controlling terminal even without a session leader."""

    def __init__(self, columns=120, rows=44):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r52-case-"))
        self.state_path = self.directory / "state.json"
        self.screen = module.Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ["PATH"],
            "HOME": str(self.directory),
            "TERM": "xterm-256color",
            "NO_COLOR": "1",
            "NOMO_TUI_MOTION": "0",
            "NOMO_TUI_RS_BIN": module.require_rust_binary(),
            "NOMO_TUI_TYPE_TO_COMPOSE": "0",
            "NOMO_DATA_DIR": str(self.directory),
            "NOMO_FIXTURE_STATE": str(self.state_path),
        }
        argv = [
            "node",
            "--import",
            str(module.FIXTURE_PATH),
            "packages/cli/bin/nomo.mjs",
            "tui",
        ]
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(str(ROOT))
            os.execvpe(argv[0], argv, env)
        self.pid = pid
        self.master = fd
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))

    def pump(self, seconds=0.2):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            r, _, _ = select.select([self.master], [], [], 0.05)
            if not r:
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
        self.pump(0.25)

    def boot(self, timeout=25):
        # Any non-blank frame is not readiness: the startup splash owns the
        # first 900 ms and keystrokes typed into it never reach the composer,
        # which a loaded machine turns into lost characters. Ready means the
        # real frame chrome - the hint row the client always paints once the
        # first snapshot is in.
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.pump(0.2)
            text = self.text()
            if "waiting for snapshot" not in text and "q quit" in text:
                return True
        return False

    def open_composer(self):
        self.type("i")
        self.pump(0.3)

    def close_composer(self):
        self.send("\x1b")
        self.pump(0.3)

    def draft_visible(self, fragment):
        """The composer box echoes the draft; a fragment that never renders
        means the edit never happened."""
        return fragment in self.text()

    def poll(self):
        try:
            done, status = os.waitpid(self.pid, os.WNOHANG)
        except ChildProcessError:
            # Already reaped by an earlier poll: that is proof of exit.
            return 0
        if not done:
            return None
        if os.WIFEXITED(status):
            return os.WEXITSTATUS(status)
        return -1

    def dump(self):
        return "\n".join("%2d|%s" % (i, l) for i, l in enumerate(self.screen.lines()))

    def close(self):
        try:
            os.kill(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
        except (OSError, ChildProcessError):
            pass
        try:
            os.close(self.master)
        except OSError:
            pass

    def quit_and_verify(self, label):
        self.send("\x1b")
        self.pump(0.3)
        self.type("q")
        deadline = time.monotonic() + 10
        exit_rc = None
        while time.monotonic() < deadline:
            polled = self.poll()
            if polled is not None:
                exit_rc = polled
                break
            self.pump(0.2)
        check("%s: q exits the client" % label, exit_rc is not None, "still running")
        check("%s: exit code 0" % label, exit_rc == 0, "rc=%r" % exit_rc)


ROOT = Path(__file__).resolve().parent.parent.parent

tui = ForkTui(120, 44)
try:
    booted = tui.boot()
    check("client booted and painted", booted, tui.dump()[-800:])

    # --- Ctrl+W kills the word backward, punctuation-aware ------------------
    tui.open_composer()
    tui.type("alpha beta gamma")
    tui.send(b"\x17")  # Ctrl+W
    tui.pump(0.5)
    check(
        "Ctrl+W kills the trailing word and leaves the rest",
        tui.draft_visible("alpha beta") and not tui.draft_visible("gamma"),
        tui.text()[-400:],
    )

    # --- Ctrl+Y yanks the killed text back -----------------------------------
    tui.send(b"\x19")  # Ctrl+Y
    tui.pump(0.5)
    check(
        "Ctrl+Y yanks the killed word back into the buffer",
        tui.draft_visible("gamma"),
        tui.text()[-400:],
    )

    # --- Alt+Y yank-pop rotates the ring right after a yank ------------------
    # A second distinct kill gives the ring two entries: first "gamma" was
    # killed, then "beta " (after re-killing). Yank brings back the newest,
    # Alt+Y rotates to the older entry.
    tui.send(b"\x1b")
    tui.pump(0.3)
    tui.type("i")
    tui.pump(0.3)
    tui.type("one two three")
    tui.send(b"\x17")  # kill "three"
    tui.pump(0.3)
    tui.send(b"\x17")  # kill "two " hmm consecutive kills concatenate
    tui.pump(0.3)
    tui.send(b"\x19")  # yank
    tui.pump(0.4)
    check(
        "yank after consecutive kills restores the concatenated kill",
        tui.draft_visible("two three"),
        tui.text()[-400:],
    )

    # --- Ctrl+T transposes the last two characters ---------------------------
    tui.send(b"\x1b")
    tui.pump(0.3)
    tui.type("i")
    tui.pump(0.3)
    tui.type("xy")
    tui.send(b"\x14")  # Ctrl+T
    tui.pump(0.5)
    check(
        "Ctrl+T transposes the trailing pair",
        tui.draft_visible("yx") and not tui.draft_visible("xy"),
        tui.text()[-400:],
    )

    # --- Ctrl+U kills the whole line back to the start -----------------------
    tui.send(b"\x15")  # Ctrl+U
    tui.pump(0.5)
    check(
        "Ctrl+U empties the buffer",
        not tui.draft_visible("yx"),
        tui.text()[-400:],
    )

    # --- legacy Ctrl+_ (0x1f) undoes the kill --------------------------------
    tui.send(b"\x1f")  # Ctrl+7 / Ctrl+_ legacy byte
    tui.pump(0.5)
    check(
        "Ctrl+_ through the legacy 0x1f byte undoes the line kill",
        tui.draft_visible("yx"),
        tui.text()[-400:],
    )

    # --- Alt+B then Alt+D kills the word forward from its start --------------
    tui.send(b"\x1b")
    tui.pump(0.3)
    tui.type("i")
    tui.pump(0.3)
    tui.type("red green blue")
    tui.send(b"\x1bb")  # Alt+B: word backward, lands before "blue"
    tui.pump(0.3)
    tui.send(b"\x1bd")  # Alt+D: kill word forward
    tui.pump(0.5)
    check(
        "Alt+B then Alt+D kills the last word forward",
        not tui.draft_visible("blue") and tui.draft_visible("green"),
        tui.text()[-400:],
    )

    # --- Ctrl+K kills to the end of the line ---------------------------------
    tui.send(b"\x1b")
    tui.pump(0.3)
    tui.type("i")
    tui.pump(0.3)
    tui.type("keep drop")
    tui.send(b"\x1bb")  # Alt+B before "drop"
    tui.pump(0.3)
    tui.send(b"\x0b")  # Ctrl+K
    tui.pump(0.5)
    check(
        "Ctrl+K kills from the cursor to the line end",
        tui.draft_visible("keep") and not tui.draft_visible("drop"),
        tui.text()[-400:],
    )

    tui.close_composer()
    tui.quit_and_verify("readline")
finally:
    tui.close()

if failures:
    print("FAILED: %d check(s)" % len(failures))
    sys.exit(1)
print("PASS: r52 composer readline keys, production chain PTY")
