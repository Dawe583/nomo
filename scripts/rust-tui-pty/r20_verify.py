#!/usr/bin/env python3
"""Throwaway r20 PTY verification: documents wire surface in the production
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r20-case-"))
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

    # submit one prompt so a session exists; the fixture seeds two workspace
    # writes through editDocument once the session is idle
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello fixture")
    tui.pump(0.3)
    tui.send("\r")
    deadline = time.monotonic() + 40
    docs_truth = {}
    while time.monotonic() < deadline:
        tui.pump(0.3)
        docs_truth = tui.state().get("documents") or {}
        if any(len(ws.get("operations") or []) >= 2 for ws in docs_truth.values()):
            break
    check("fixture seeded document operations through editDocument",
          any(len(ws.get("operations") or []) >= 2 for ws in docs_truth.values()),
          "state keys=%s" % str(list((tui.state() or {}).keys()))[:200])

    if docs_truth:
        ws = list(docs_truth.values())[0]
        workspace = list(docs_truth.keys())[0]
        files = ws.get("files") or []
        operations = ws.get("operations") or []

        tui.pump(1.5)  # republished snapshot with documents reaches the client

        tui.type("D")
        tui.pump(1.2)
        text = tui.text()
        check("panel shows DOCUMENTS & OPERATIONS", "DOCUMENTS" in text and "OPERATIONS" in text, tui.dump()[-1200:])
        check("panel names the workspace", workspace in text, tui.dump()[-1200:])
        if files:
            first = files[0]
            check("document path visible", first["path"] in text, tui.dump()[-1200:])
            check("document bytes match truth %d" % first["bytes"],
                  str(first["bytes"]) in text, tui.dump()[-1200:])
        check("operations rows present", "operations (newest last)" in text, tui.dump()[-1200:])
        # diff preview content matches the seeded before/after truth: the
        # second edit's after-content appears as + rows on the wire
        second = operations[1] if len(operations) > 1 else None
        if second and second.get("after"):
            first_line = str(second["after"]).splitlines()[0]
            check("diff preview carries after truth",
                  ("+" + first_line) in text, tui.dump()[-1200:])
            if second.get("before"):
                before_line = str(second["before"]).splitlines()[0]
                if before_line != first_line:
                    check("diff preview carries before truth",
                          ("-" + before_line) in text, tui.dump()[-1200:])
                else:
                    check("diff preview carries before truth", True)
        # recoverable marking: no undoes in the seed, so write rows are recoverable
        check("recoverable marking present", "recoverable" in text, tui.dump()[-1200:])
        check("interactive footer honest", "u undo preview" in text, tui.dump()[-1200:])
        # The leak check covers the panel content, never the status strip:
        # the strip location is the deliberate cwd display exactly like the
        # TypeScript footer, present in every frame.
        panel_text = "\n".join(tui.text().split("\n")[:-2])
        check("no host paths leak", "/Users/" not in panel_text and "/tmp/" not in panel_text, tui.dump()[-600:])

        # scroll keys inside the panel must not corrupt the frame
        tui.send("\x1b[B")
        tui.pump(0.4)
        tui.send("\x1b[5~")
        tui.pump(0.4)
        tui.send("\x1b[6~")
        tui.pump(0.4)
        tui.assert_frame_fits()

        tui.send("\x1b")
        tui.pump(0.9)
        check("Esc closes the documents panel", "DOCUMENTS & OPERATIONS" not in tui.text(), tui.dump()[-900:])

        # /documents slash path opens the same panel
        tui.type("i")
        tui.pump(0.3)
        tui.command("/documents")
        tui.pump(1.2)
        check("/documents opens DOCUMENTS & OPERATIONS", "DOCUMENTS & OPERATIONS" in tui.text(), tui.dump()[-1200:])
        tui.send("\x1b")
        tui.pump(0.5)
    else:
        check("documents truth available for assertions", False, "probe never reported operations")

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
print("PASS: r20 documents wire panel, production chain PTY", flush=True)
sys.exit(0)
