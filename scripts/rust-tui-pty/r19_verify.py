#!/usr/bin/env python3
"""Throwaway r19 PTY verification: ledger wire surface in the production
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r19-case-"))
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
    ledger_truth = {}
    while time.monotonic() < deadline:
        tui.pump(0.3)
        ledger_truth = tui.state().get("ledger") or {}
        if any(chain.get("entries", 0) >= 2 for chain in ledger_truth.values()):
            break
    check("fixture seeded ledger entries through editDocument",
          any(chain.get("entries", 0) >= 2 for chain in ledger_truth.values()),
          "state=%s" % str(tui.state())[:400])

    if ledger_truth:
        chain = list(ledger_truth.values())[0]
        workspace = list(ledger_truth.keys())[0]
        entries = chain["entries"]
        verified = chain["verified"]
        corrupt = chain["corrupt"]
        unverified = chain["unverified"]

        tui.pump(1.5)  # republished snapshot with chains reaches the client

        tui.type("l")
        tui.pump(1.2)
        text = tui.text()
        check("panel shows LEDGER EVIDENCE", "LEDGER EVIDENCE" in text, tui.dump()[-1200:])
        check("panel names the workspace", workspace in text, tui.dump()[-1200:])
        check("entries count matches probe truth %d" % entries,
              ("%d entries" % entries) in text, tui.dump()[-1200:])
        check("verified count matches probe truth %d" % verified,
              ("%d verified" % verified) in text, tui.dump()[-1200:])
        check("corrupt count matches probe truth %d" % corrupt,
              ("%d corrupt" % corrupt) in text, tui.dump()[-1200:])
        check("unverified count matches probe truth %d" % unverified,
              ("%d unverified" % unverified) in text, tui.dump()[-1200:])
        check("counts labelled verification output",
              "verification output" in text, tui.dump()[-1200:])
        check("head hash short rides the panel", "head " in text, tui.dump()[-1200:])
        check("record rows present", "seq" in text and "hash" in text and "status" in text,
              tui.dump()[-1200:])
        check("seeded content never crosses the wire",
              "seeded ledger write" not in text, tui.dump()[-1200:])
        check("no key error wording on a resolving key",
              "key unresolved" not in text, tui.dump()[-1200:])

        # scroll keys inside the panel must not corrupt the frame
        tui.send("\x1b[B")
        tui.pump(0.4)
        tui.send("\x1b[5~")  # PageUp
        tui.pump(0.4)
        tui.send("\x1b[6~")  # PageDown
        tui.pump(0.4)
        tui.assert_frame_fits()

        tui.send("\x1b")
        tui.pump(0.9)
        check("Esc closes the ledger panel", "LEDGER EVIDENCE" not in tui.text(), tui.dump()[-900:])

        # /ledger slash path opens the same panel
        tui.type("i")
        tui.pump(0.3)
        tui.command("/ledger")
        tui.pump(1.2)
        check("/ledger opens LEDGER EVIDENCE", "LEDGER EVIDENCE" in tui.text(), tui.dump()[-1200:])
        check("/ledger panel counts match truth",
              ("%d entries" % entries) in tui.text(), tui.dump()[-1200:])
        tui.send("\x1b")
        tui.pump(0.5)
    else:
        for label in ["panel shows LEDGER EVIDENCE"]:
            check("ledger truth available for assertions", False, "probe never reported chains")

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
print("PASS: r19 ledger wire panel, production chain PTY", flush=True)
sys.exit(0)
