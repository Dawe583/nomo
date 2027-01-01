#!/usr/bin/env python3
"""Throwaway r34 PTY verification: runs wire surface in the production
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
spec = importlib.util.spec_from_file_location("nomo_r34_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r34-case-"))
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
            # Drives one genuine failed provider run, then leaves one genuine
            # slow run active. The fixture probe only reads back the states
            # the workbench itself derives.
            "NOMO_FIXTURE_RUNS_SEED": "1",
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

    # Create the first real session. The fixture seed machine then drives a
    # genuine provider failure and starts a genuine slow run.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello fixture")
    tui.pump(0.3)
    tui.send("\r")

    deadline = time.monotonic() + 55
    runs_truth = []
    while time.monotonic() < deadline:
        tui.pump(0.4)
        runs_truth = tui.state().get("runs") or []
        states = {row.get("state") for row in runs_truth}
        if "running" in states and "failed" in states:
            break
    states = {row.get("state") for row in runs_truth}
    check("fixture reports genuine running and failed runs",
          "running" in states and "failed" in states,
          "states=%s state=%s" % (sorted(str(s) for s in states), str(tui.state())[:500]))

    if runs_truth:
        tui.pump(1.5)  # republished snapshot with runs rows reaches the client

        tui.type("R")
        tui.pump(1.2)
        text = tui.text()
        check("R opens the RUNS panel", "RUNS" in text, tui.dump()[-1200:])
        check("panel carries honest run count", "runs" in text and "newest first" in text, tui.dump()[-1200:])
        check("running state visible", "running" in text, tui.dump()[-1200:])
        check("failed state visible", "failed" in text, tui.dump()[-1200:])
        check("model visible", "fixture-model" in text, tui.dump()[-1200:])
        check("reconcile flag column visible", "reconcile" in text, tui.dump()[-1200:])
        check("unmeasured progress is absence not zero percent", " 0%" not in text, tui.dump()[-1200:])

        # j/k and page keys inside the panel must not corrupt the frame.
        tui.send("j")
        tui.pump(0.3)
        tui.send("k")
        tui.pump(0.3)
        tui.send("\x1b[5~")
        tui.pump(0.3)
        tui.send("\x1b[6~")
        tui.pump(0.4)
        tui.assert_frame_fits()

        tui.send("\x1b")
        tui.pump(0.8)
        check("Esc closes the runs panel", "RUNS" not in tui.text(), tui.dump()[-900:])

        # /runs opens the same panel through the slash path.
        tui.type("i")
        tui.pump(0.3)
        tui.command("/runs")
        tui.pump(1.0)
        check("/runs opens the RUNS panel", "RUNS" in tui.text(), tui.dump()[-1200:])
        check("/runs panel still shows running", "running" in tui.text(), tui.dump()[-1200:])
        tui.send("\x1b")
        tui.pump(0.5)

        # Sending run.stop is not a terminal receipt. Check the visible
        # request and the independent Workbench outcome separately.
        tui.send("s")
        tui.pump(0.4)
        check("s requests a stop without claiming completion",
              "Stop requested. A dispatched tool may still complete. Check /runs." in tui.text()
              and "Run stopped." not in tui.text(), tui.dump()[-900:])
        active = {row["runId"] for row in runs_truth if row["state"] == "running"}
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            runs = tui.state().get("runs", [])
            stopped = {row["runId"] for row in runs
                       if row["status"] == "cancelled" and row["state"] == "stopped"}
            if active <= stopped:
                break
            tui.pump(0.1)
        check("Workbench confirms the selected stop and keeps the failed run",
              bool(active) and active <= stopped and any(row["state"] == "failed" for row in runs),
              "runs=%s" % runs)
    else:
        check("runs truth available for assertions", False, "probe never reported runs")

    tui.assert_frame_fits()

    # q exits the client after the stop.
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
print("PASS: r34 runs wire panel, production chain PTY", flush=True)
sys.exit(0)
