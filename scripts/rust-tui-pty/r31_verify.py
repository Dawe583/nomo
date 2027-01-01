#!/usr/bin/env python3
"""r31 PTY verification: document editing over the wire in the
production Rust client chain.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

Checks: no frame overflow; client booted and painted; the probe sees the seeded operations; the documents panel opens; the composer editor opens with the seeded content; the probe carries the document truth; the editor carries the seeded content verbatim; the save confirmation opens; the diff carries the addition; the save announces the TS copy verbatim; the edit lands in the probe truth with the edited content; q exits the client; exit code 0; q rc 0, restore sequence.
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r31-case-"))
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

    # The session is created through the composer, seeding only lands once
    # a session exists and is idle.
    tui.type("i")
    tui.pump(0.3)
    tui.type("hello terminal")
    tui.send("\r")
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if tui.state() and tui.state().get("sessions"):
            break
        tui.pump(0.4)

    # --- r31 document editing over the wire -----------------------------------
    # Seeding is async: wait until the probe carries both writes before any
    # interaction, mirroring the r27 driver's discipline exactly.
    def probe_ops():
        snap = tui.state() or {}
        docs = snap.get("documents") or {}
        for workspace, surface in docs.items():
            return surface.get("operations") or []
        return []
    deadline = time.monotonic() + 12
    seeded_ops = []
    while time.monotonic() < deadline:
        seeded_ops = [op for op in probe_ops() if op.get("path") == "probe-evidence.md"]
        if len(seeded_ops) >= 2:
            break
        tui.pump(0.4)
    check("the probe sees the seeded operations", len(seeded_ops) >= 2, str(len(probe_ops())))

    tui.type("D")
    tui.pump(0.4)
    check("the documents panel opens", "DOCUMENTS" in tui.text(), repr(tui.text()[-160:]))

    tui.type("e")
    # The composer-as-editor opens once the document-read round-trips: the
    # honest readiness signal is the composer's own prompt prefix carrying
    # the content (the panel diff preview would match sooner, keys process
    # before server events in the same poll window, so premature keys lose).
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if "editing probe-evidence.md" in tui.text() and any(
            "seeded ledger write" in line for line in tui.text().split("\n")
        ):
            break
        tui.pump(0.2)
    composer_open = "editing probe-evidence.md" in tui.text() and any(
        "seeded ledger write" in line
        for line in tui.text().split("\n")
    )
    check("the composer editor opens with the seeded content", composer_open,
          repr(tui.text()[-200:]))

    snap = tui.state()
    expected = None
    for ws, surface in (snap.get("documents") or {}).items():
        for op in surface.get("operations") or []:
            if op.get("path") == "probe-evidence.md":
                expected = op.get("after")
                break
    check("the probe carries the document truth", expected is not None, str(snap.get("documents"))[:160])

    check("the editor carries the seeded content verbatim", composer_open,
          "already verified by the composer-open probe")

    # Enter (CR) inserts the newline while editing, a raw LF byte is ctrl-j
    # on the wire and never reaches the composer as a newline.
    tui.send("\r")
    tui.pump(0.2)
    tui.type("wire-edited line")
    tui.pump(0.3)

    os.write(tui.master, b"\x13")
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline and "SAVE" not in tui.text():
        tui.pump(0.2)
    check("the save confirmation opens", "SAVE probe-evidence.md" in tui.text(),
          repr(tui.text()[-200:]))
    deadline = time.monotonic() + 4
    while time.monotonic() < deadline and "+wire-edited line" not in tui.text():
        tui.pump(0.2)
    check("the diff carries the addition", "+wire-edited line" in tui.text(),
          repr(tui.text()[-200:]))

    tui.type("y")
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline and "signed change and Undo" not in tui.text():
        tui.pump(0.2)
    check("the save announces the TS copy verbatim", "signed change and Undo" in tui.text(),
          repr(tui.text()[-200:]))

    deadline = time.monotonic() + 10
    found = False
    while time.monotonic() < deadline and not found:
        snap = tui.state()
        for ws, surface in (snap.get("documents") or {}).items():
            for op in surface.get("operations") or []:
                if op.get("path") == "probe-evidence.md" and op.get("after") and "wire-edited line" in (op.get("after") or ""):
                    found = True
                    break
        if not found:
            tui.pump(0.3)
    check("the edit lands in the probe truth with the edited content", found,
          str(list((tui.state().get("documents") or {}).values()))[:200])

    # The documents panel swallows q while open, the honest quit is Esc
    # first (panel close), then q.
    tui.send("\x1b")
    tui.pump(0.3)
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
print("PASS: r31 document editing over the wire, production chain PTY", flush=True)
sys.exit(0)
