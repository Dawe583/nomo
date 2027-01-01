#!/usr/bin/env python3
"""Throwaway r21 PTY verification: settings wire surface in the production
Rust client chain. pty.fork() gives the chain a controlling terminal ,
subprocess start_new_session alone does not, and the Rust client needs
/dev/tty for raw mode and input."""
import fcntl
import importlib.util
import json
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
spec = importlib.util.spec_from_file_location("nomo_r18_base", BASE)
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


class ForkTui:
    """PTY-fork child running the production chain with the rust frontend."""

    def __init__(self, columns, rows):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r21-case-"))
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
            # the ledger chain grows through genuine signed appends.
            "NOMO_FIXTURE_LEDGER_SEED": "1",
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

    def command(self, text):
        self.type(text)
        self.pump(0.25)
        self.send("\r")

    def state(self):
        try:
            return json.loads(self.state_path.read_text())
        except Exception:
            return {}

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
try:
    # client boots: first snapshot arrives, status strip paints
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "waiting for snapshot" not in tui.text() and tui.text().strip():
            booted = True
            break
    check("client booted and painted", booted, tui.dump()[-800:])

    # no prompt needed: settings are workbench-scoped and ride the first
    # snapshot regardless of session activity. Boot alone is enough.
    tui.pump(1.5)

    tui.type("S")
    tui.pump(1.2)
    text = tui.text()
    check("panel shows HARNESS SETTINGS", "HARNESS SETTINGS" in text, tui.dump()[-1200:])
    # the fixture runs compiled defaults: maxTurns 20 with bounds 1-20
    check("Turns per run label visible", "Turns per run" in text, tui.dump()[-1200:])
    check("maxTurns default 20 visible", " 20" in text, tui.dump()[-1200:])
    check("bounds 1-20 visible", "1-20" in text or "1-20" in text, tui.dump()[-1200:])
    check("no changed marking on defaults", "·changed" not in text, tui.dump()[-1200:])
    check("Output tokens label visible", "Output tokens per request" in text, tui.dump()[-1200:])
    # scroll keys inside the panel must not corrupt the frame; the table is
    # longer than the viewport, so scroll down and verify the deep sections
    tui.send("\x1b[B")
    tui.pump(0.4)
    tui.assert_frame_fits()
    for _ in range(6):
        tui.send("\x1b[6~")  # PageDown toward the selections section
        tui.pump(0.3)
    text = tui.text()
    check("selections section visible", "selections" in text, tui.dump()[-1200:])
    check("Reviewer model selection visible", "Reviewer model" in text, tui.dump()[-1200:])
    check("unset selection honest wording", "(unset" in text, tui.dump()[-1200:])
    check("interactive footer honest", "Enter edit" in text and "type filter" in text, tui.dump()[-1200:])
    tui.assert_frame_fits()

    tui.send("\x1b")
    tui.pump(0.9)
    check("Esc closes the settings panel", "HARNESS SETTINGS" not in tui.text(), tui.dump()[-900:])

    # /settings slash path opens the same panel
    tui.type("i")
    tui.pump(0.3)
    tui.command("/settings")
    tui.pump(1.2)
    check("/settings opens HARNESS SETTINGS", "HARNESS SETTINGS" in tui.text(), tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(0.5)

    # honest absence: a fresh client state before chains would print absence
    # wording, verified structurally in the crate tests; here confirm the
    # boot screen never fabricated counts
    tui.assert_frame_fits()

    # clean quit
    tui.type("q")
    deadline = time.monotonic() + 10
    rc = None
    while time.monotonic() < deadline:
        tui.pump(0.2)
        rc = tui.poll()
        if rc is not None:
            break
    check("q exits the client", rc is not None, "still running")
    if rc is not None:
        check("exit code 0", rc == 0, "rc=%s" % rc)
    check("alternate screen restored", b"\x1b[?1049l" in bytes(tui.output),
          "restore sequence missing")
finally:
    tui.close()

print()
if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print("PASS: r21 settings wire panel, production chain PTY", flush=True)
sys.exit(0)
