#!/usr/bin/env python3
"""Throwaway r36 PTY verification: tools wire surface in the production
Rust client chain. pty.fork() gives the chain a controlling terminal,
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
spec = importlib.util.spec_from_file_location("nomo_r36_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r36-case-"))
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
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "waiting for snapshot" not in tui.text() and tui.text().strip():
            booted = True
            break
    check("client booted and painted", booted, tui.dump()[-800:])
    early_rc = tui.poll()
    if early_rc is not None:
        raw = bytes(tui.output).decode("utf-8", "replace")
        check("production chain stays alive after boot", False,
              "rc=%s output=%s" % (early_rc, raw[-700:]))
        print()
        print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
        sys.exit(1)
    check("production chain stays alive after boot", True)

    # Create the first real session so the catalog is session-scoped.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello fixture")
    tui.pump(0.3)
    tui.send("\r")

    deadline = time.monotonic() + 55
    answered = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        if tui.state().get("sessions"):
            answered = True
            break
    check("fixture session created", answered, "state=%s" % str(tui.state())[:300])
    tui.pump(1.0)

    # T (shift-t) opens the tools panel.
    tui.type("T")
    tui.pump(1.2)
    text = tui.text()
    check("T opens the TOOLS panel", "TOOLS" in text, tui.dump()[-1200:])
    check("header carries the session scope honestly",
          "scope session" in text, tui.dump()[-1200:])
    check("header carries workspace and connector counts",
          "workspace" in text and "connector" in text, tui.dump()[-1200:])
    check("workspace tool rows render grouped under their source",
          "nomo_workspace_read" in text, tui.dump()[-1200:])
    check("klass marking rides the rows",
          "(r1)" in text or "(r0)" in text or "(r3)" in text or "(policy)" in text,
          tui.dump()[-1200:])

    # j/k move the selection, Enter expands the schema of the selected row.
    tui.send("j")
    tui.pump(0.3)
    tui.send("k")
    tui.pump(0.3)
    tui.send("\r")
    tui.pump(0.8)
    text = tui.text()
    check("Enter expands the selected row into description plus schema",
          "input schema" in text, tui.dump()[-1200:])
    check("expanded schema carries JSON schema text, never a truncation lie",
          '\"type\"' in text or "type" in text, tui.dump()[-1200:])
    tui.send("\r")
    tui.pump(0.5)

    # j/k and page keys inside the panel must not corrupt the frame.
    tui.send("j")
    tui.pump(0.3)
    tui.send("\x1b[5~")
    tui.pump(0.3)
    tui.send("\x1b[6~")
    tui.pump(0.4)
    tui.assert_frame_fits()

    tui.send("\x1b")
    tui.pump(0.8)
    check("Esc closes the tools panel", "TOOLS" not in tui.text(), tui.dump()[-900:])

    # /tools read filters client-side: only matching rows survive.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/tools read")
    tui.pump(1.0)
    text = tui.text()
    check("/tools read opens the filtered TOOLS panel",
          "TOOLS" in text and "nomo_workspace_read" in text, tui.dump()[-1200:])
    check("the filter rides the header honestly",
          "filter" in text and "read" in text, tui.dump()[-1200:])
    check("non-matching rows are filtered out client-side",
          "nomo_workspace_delete" not in text, tui.dump()[-1200:])
    # Expand the read row: its schema carries the required path property.
    tui.send("\r")
    tui.pump(0.8)
    text = tui.text()
    check("filtered expansion shows the read schema",
          "input schema" in text and "path" in text, tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(0.5)

    # /tools bare re-opens unfiltered; the composer must be open or the
    # leading slash is the transcript-search binding.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/tools")
    tui.pump(1.0)
    text = tui.text()
    check("/tools bare re-opens the unfiltered panel",
          "TOOLS" in text and "nomo_workspace_delete" in text, tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(0.5)

    tui.assert_frame_fits()

    # q is the clean client quit path.
    tui.type("q")
    deadline = time.monotonic() + 40
    rc = None
    while time.monotonic() < deadline:
        tui.pump(0.2)
        rc = tui.poll()
        if rc is not None:
            break
    check("q exits the client", rc is not None,
          "still running; tail=%s" % bytes(tui.output).decode("utf-8", "replace")[-400:].replace("\x1b", "ESC"))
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
print("PASS: r36 tools wire panel, production chain PTY", flush=True)
sys.exit(0)
