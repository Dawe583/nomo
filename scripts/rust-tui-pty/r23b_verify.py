#!/usr/bin/env python3
"""Throwaway r23b PTY verification: settings writes over the wire in the
production Rust client chain.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

Checks: the settings panel opens with the r21 fixture truth, the j/k selection
cursor rides the maxTurns row, e opens a composer-style edit prompt pre-filled
with the row's current value, a valid patch republishes the panel with the
changed value and changed:true marking, an out-of-range patch rejects naming
the registry bounds with NO state mutation, /settings key value writes
directly, Esc cancels mutate nothing, q rc 0, restore sequence.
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r23b-case-"))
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

    # S opens the settings panel, the r21 truth must ride unchanged.
    tui.type("S")
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "HARNESS SETTINGS" in tui.text():
            break
    text = tui.text()
    check("panel opens with the header", "HARNESS SETTINGS" in text, text[-800:])
    check("maxTurns row visible", "Turns per run" in text, text[-800:])
    check("default maxTurns 20 rides", "20" in text, text[-800:])
    check(
        "defaults carry no changed marking",
        not any(badge in text for badge in ("*changed", "\u00b7changed", " changed")),
        tui.text()[-800:],
    )
    # The footer guidance rows sit at the panel bottom, past the scroll fold
    # at this viewport. PageDown toward the bottom and verify they render.
    deadline = time.monotonic() + 10
    footer_seen = False
    while time.monotonic() < deadline:
        text = tui.text()
        if "Enter edit" in text and "type filter" in text:
            footer_seen = True
            break
        before = text
        tui.send("\x1b[6~")
        tui.pump(0.4)
        if tui.text() == before:
            break
    check("the footer guides the edit flow", footer_seen, tui.text()[-500:])
    # Back to the top for the selection checks.
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        before = tui.text()
        tui.send("\x1b[5~")
        tui.pump(0.3)
        if tui.text() == before:
            break
    check(
        "the read-only claim is gone, this wave is a mutation wave",
        "read-only panel" not in text,
    )

    # maxTurns is the first registry row: the default cursor already rests
    # on it, pressing Down would move AWAY, so this verifies the initial
    # state first, then one Down/Up round trip for the movement itself.
    # The TypeScript panel arrows navigate; printable keys filter.
    text = tui.text()
    cursor_lines = [line for line in text.splitlines() if "\u25b8" in line]
    check(
        "the selection cursor rests on the maxTurns row by default",
        any("Turns per run" in line for line in cursor_lines),
        cursor_lines[:2],
    )
    tui.send("\x1b[B")
    tui.pump(0.5)
    cursor_lines = [line for line in tui.text().splitlines() if "\u25b8" in line]
    moved = any("Output tokens" in line for line in cursor_lines)
    check("Down moves the cursor to the next row", moved, cursor_lines[:2])
    tui.send("\x1b[A")
    tui.pump(0.5)
    cursor_lines = [line for line in tui.text().splitlines() if "\u25b8" in line]
    check(
        "Up moves the cursor back to maxTurns",
        any("Turns per run" in line for line in cursor_lines),
        cursor_lines[:2],
    )

    # Enter opens the edit prompt pre-filled with the row's current
    # value, exactly the TypeScript activateSetting.
    tui.send("\r")
    tui.pump(0.8)
    text = tui.text()
    check("the edit overlay opens", "EDIT" in text, text[-600:])
    check("the overlay names the setting", "maxTurns" in text, text[-600:])
    check(
        "the overlay footer guides honestly",
        "Enter apply" in text and "Esc cancel" in text,
        text[-400:],
    )
    check("numeric guidance renders", "numeric limit" in text, text[-400:])
    check(
        "the prompt pre-fills the current value 20",
        "20" in text,
        text[-400:],
    )

    # Esc cancel mutates nothing.
    tui.send("\x1b")
    tui.pump(0.8)
    text = tui.text()
    check("Esc closes the edit prompt", "EDIT" not in text, text[-300:])
    check("the cancel notice is honest", "edit cancelled" in text, text[-300:])

    # Re-open the edit prompt and apply a valid patch: 20 -> 10.
    tui.send("\r")
    tui.pump(0.6)
    tui.send("\x15")
    tui.pump(0.2)
    tui.type("10")
    tui.pump(0.2)
    tui.send("\r")
    # Condition wait, not a fixed pump: the write roundtrip through the
    # workbench stretches under parallel battery load, and a fixed 2s window
    # is exactly what flaked in the battery sweeps.
    deadline = time.monotonic() + 12
    applied = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "settings patch applied" in tui.text():
            applied = True
            break
    text = tui.text()
    check("the acceptance notice surfaces", applied, text[-400:])
    # The republished panel echoes value 10 with changed:true, default riding.
    deadline = time.monotonic() + 10
    echoed = False
    while time.monotonic() < deadline:
        text = tui.text()
        maxturns_lines = [line for line in text.splitlines() if "Turns per run" in line]
        if (
            maxturns_lines
            and "10" in maxturns_lines[0]
            and "changed" in maxturns_lines[0]
        ):
            echoed = True
            break
        tui.pump(0.4)
    check(
        "the panel republishes with value 10 and changed marking",
        echoed,
        maxturns_lines[0][:150] if maxturns_lines else text[-400:],
    )

    # Out-of-range: maxTurns bounds are 1-20; 40 rejects naming both bounds.
    tui.send("\r")
    tui.pump(0.5)
    tui.send("\x15")
    tui.pump(0.2)
    tui.type("40")
    tui.pump(0.2)
    tui.send("\r")
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "settings patch refused" in tui.text():
            break
    text = tui.text()
    check(
        "the rejection notice surfaces", "settings patch refused" in text, text[-400:]
    )
    check(
        "the rejection names the registry bounds",
        "must be between 1 and 20" in text,
        text[-400:],
    )
    maxturns_lines = [line for line in text.splitlines() if "Turns per run" in line]
    check(
        "the refused patch mutates nothing, 10 stands",
        bool(maxturns_lines)
        and "10" in maxturns_lines[0]
        and "12" not in maxturns_lines[0],
        maxturns_lines[0][:120] if maxturns_lines else text[-400:],
    )

    # /settings key value writes directly without the overlay. The open
    # panel captures keys, so close it first, same discipline as /undo.
    tui.send("\x1b")
    tui.pump(0.5)
    tui.type("i")
    tui.pump(0.4)
    tui.type("/settings maxTurns 12")
    tui.send("\r")
    tui.pump(2.0)
    # Reopen the panel, the echo rides the republished snapshot, and the
    # rows only render while the panel is open.
    tui.type("S")
    tui.pump(1.0)
    deadline = time.monotonic() + 10
    direct = False
    while time.monotonic() < deadline:
        text = tui.text()
        maxturns_lines = [line for line in text.splitlines() if "Turns per run" in line]
        if maxturns_lines and "12" in maxturns_lines[0]:
            direct = True
            break
        tui.pump(0.4)
    check(
        "/settings key value writes directly, the panel echoes 12",
        direct,
        maxturns_lines[0][:150] if maxturns_lines else text[-400:],
    )

    # Unknown key is an honest client-side notice, never a sent patch.
    tui.send("\x1b")
    tui.pump(0.5)
    tui.type("i")
    tui.pump(0.3)
    tui.type("/settings nopeKey 5")
    tui.send("\r")
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "unknown setting nopeKey" in tui.text():
            break
    text = tui.text()
    check(
        "unknown keys name themselves honestly",
        "unknown setting nopeKey" in text,
        text[-400:],
    )

    # Non-numeric input for a numeric row rejects client-side. The composer
    # closes on submit, so i reopens it.
    tui.type("i")
    tui.pump(0.3)
    tui.type("/settings maxTurns abc")
    tui.send("\r")
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "not a number" in tui.text():
            break
    text = tui.text()
    check(
        "non-numeric input never reaches the wire", "not a number" in text, text[-400:]
    )

    # Esc closes the panel.
    tui.send("\x1b")
    tui.pump(0.5)
    text = tui.text()
    check("Esc closes the settings panel", "HARNESS SETTINGS" not in text, text[-200:])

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
        # restore sequence: the final bytes carry the alternate-screen exit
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
print("PASS: r23b settings writes over the wire, production chain PTY", flush=True)
sys.exit(0)
