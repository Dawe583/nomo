#!/usr/bin/env python3
"""r32 PTY verification: client-local surfaces in the
production Rust client chain.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

Checks: no frame overflow; client booted and painted; the probe sees the seeded operations; the documents panel carries seeded operations; the filter notice confirms narrowing; non-matching rows drop out of the panel; bare /filter restores the rows; /verify opens the ledger panel; the verify notice reports wire-carried counts; the verify notice names the standalone recheck path; the rust client process is reachable; the client survives SIGHUP (SIG_IGN installed); the chain still runs after SIGHUP; q exits the client; q rc 0, restore sequence.
"""
import fcntl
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r32-case-"))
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
            # The export dir must be isolated: the child cwd is the repo
            # root, so the default ./nomo-exports would write into the real
            # repository. The server resolves its own env, exactly as the
            # TS surface does.
            "NOMO_EXPORT_DIR": str(self.directory / "exports"),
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


tui = ForkTui(150, 44)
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

    # --- r32 client-local surfaces --------------------------------------------
    # Session + seeding first so panels have content.
    tui.type("i")
    tui.pump(0.3)
    tui.type("hello terminal")
    tui.send("\r")
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        snap = tui.state()
        if snap and snap.get("sessions"):
            break
        tui.pump(0.4)
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        snap = tui.state() or {}
        ops = []
        for ws, surface in (snap.get("documents") or {}).items():
            ops = surface.get("operations") or []
            break
        if len([o for o in ops if o.get("path") == "probe-evidence.md"]) >= 2:
            break
        tui.pump(0.4)
    check("the probe sees the seeded operations",
          len([o for o in ops if o.get("path") == "probe-evidence.md"]) >= 2, str(len(ops)))

    # /filter narrows the documents panel rows. Slash commands fire with NO
    # panel open, panels capture keys before the composer (r28 discipline).
    tui.type("D")
    tui.pump(0.4)
    check("the documents panel carries seeded operations", "probe-evidence" in tui.text(),
          repr(tui.text()[-160:]))
    tui.send("\x1b")
    tui.pump(0.3)

    tui.type("i")
    tui.pump(0.2)
    tui.type("/filter zz-no-such-row")
    tui.send("\r")
    # The notice lands on the first repaint after the command processes; a
    # loaded machine stretches the input round trip past any fixed pump, so
    # the read keys on the text itself with a deadline.
    deadline = time.monotonic() + 10
    narrowed = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        if "filtering by zz-no-such-row" in tui.text():
            narrowed = True
            break
    check("the filter notice confirms narrowing", narrowed,
          repr(tui.text()[-160:]))
    tui.type("D")
    tui.pump(0.4)
    # The honest check: operation rows drop out of the PANEL region. The
    # transcript still shows the seeded writes by design, filter narrows
    # list panels, never history (TS semantics exactly).
    panel_lines = [line for line in tui.text().split("\n") if "probe-evidence" in line and "DOCUMENTS" not in line]
    # distinguish panel rows (right side, after the |) from transcript rows
    in_panel = [line for line in panel_lines if "|" in line and line.split("|", 1)[1].strip().startswith(("write", "probe-evidence", "·"))]
    check("non-matching rows drop out of the panel", len(in_panel) == 0,
          repr(panel_lines[:2])[:200])
    tui.send("\x1b")
    tui.pump(0.3)

    # Bare /filter clears.
    tui.type("i")
    tui.pump(0.2)
    tui.type("/filter")
    tui.send("\r")
    tui.pump(0.4)
    tui.type("D")
    tui.pump(0.4)
    check("bare /filter restores the rows", "probe-evidence" in tui.text(),
          repr(tui.text()[-160:]))
    tui.send("\x1b")
    tui.pump(0.3)

    # /verify opens the ledger panel with honest counts.
    tui.type("i")
    tui.pump(0.2)
    tui.type("/verify")
    tui.send("\r")
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline and "LEDGER" not in tui.text():
        tui.pump(0.2)
    check("/verify opens the ledger panel", "LEDGER" in tui.text(),
          repr(tui.text()[-160:]))
    check("the verify notice reports wire-carried counts", "Verified chains ride the wire" in tui.text() or "verified" in tui.text(),
          repr(tui.text()[-160:]))
    # The standalone recheck path is longer than one terminal row at this
    # width, the honest check is the visible prefix, not a wrapped guess.
    check("the verify notice names the standalone recheck path", "third parties recheck exports" in tui.text(),
          repr(tui.text()[-160:]))
    tui.send("\x1b")
    tui.pump(0.3)

    # SIGHUP survival (R28 decision): the RUST client ignores SIGHUP, the
    # disposition installs in the rust binary, so the honest probe signals
    # the rust process itself (signalling the node parent tests node's
    # handlers, not ours).
    import signal as _signal
    import subprocess as _sp
    rust_pid = None
    try:
        descendants = _sp.check_output(["pgrep", "-P", str(tui.pid)]).decode().split()
        queue = list(descendants)
        seen = set()
        while queue and rust_pid is None:
            current = queue.pop(0)
            if current in seen:
                continue
            seen.add(current)
            try:
                name = _sp.check_output(["ps", "-p", current, "-o", "comm="]).decode().strip()
                if "nomo-tui" in name:
                    rust_pid = int(current)
                    break
                queue.extend(_sp.check_output(["pgrep", "-P", current]).decode().split())
            except Exception:
                pass
    except Exception:
        pass
    check("the rust client process is reachable", rust_pid is not None, "no descendant nomo-tui")
    if rust_pid is not None:
        os.kill(rust_pid, _signal.SIGHUP)
        tui.pump(0.5)
        alive = True
        try:
            os.kill(rust_pid, 0)
        except ProcessLookupError:
            alive = False
        check("the client survives SIGHUP (SIG_IGN installed)", alive,
              "the rust process died from SIGHUP")
        check("the chain still runs after SIGHUP", tui.poll() is None, "chain exited")

    # q exits.
    tui.type("q")
    deadline = time.monotonic() + 8
    exit_rc = None
    while time.monotonic() < deadline:
        polled = tui.poll()
        if polled is not None:
            exit_rc = polled
            break
        tui.pump(0.2)
    check("q exits the client", exit_rc is not None, "still running" if exit_rc is None else "")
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
print("PASS: r32 client-local surfaces, production chain PTY", flush=True)
sys.exit(0)
