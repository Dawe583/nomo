#!/usr/bin/env python3
"""r28 PTY verification: conversation surfaces over the wire in the
production Rust client chain.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

Checks: no frame overflow; client booted and painted; the queued prompt dispatches when the run stops; the follow-up answer streams after dispatch; the branch notice mirrors TS verbatim; the child session appears in the probe truth; the branch documents snapshot rides the probe truth; q exits the client; exit code 0; q rc 0, restore sequence.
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r28-case-"))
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

    def wait_text(self, needle, timeout=2):
        # Do not sleep through the busy window before the next keystroke.
        deadline = time.monotonic() + timeout
        while needle not in self.text() and time.monotonic() < deadline:
            self.pump(0.05)
        return self.text()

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

    # --- queue: submit a follow-up WHILE the fixture run streams ------------
    # The fixture stream takes time; submitting immediately catches the
    # running window.
    tui.type("i")
    tui.pump(0.3)
    tui.type("hello terminal")
    tui.send("\r")
    tui.pump(0.6)
    # The session should be running now. Submit a follow-up immediately.
    tui.type("i")
    tui.pump(0.3)
    tui.type("queued follow-up probe")
    tui.send("\r")
    text = tui.wait_text("Run is active. The prompt is queued")
    queued_notice = "Run is active. The prompt is queued and sends when it stops." in text
    check(
        "the queue notice mirrors TS verbatim while the run is active",
        queued_notice,
        text[-400:],
    )

    # --- second submit while one is queued refuses honestly ------------------
    # Fired immediately: the fixture stream is still mid-flight, so the
    # session is provably busy, no settle race.
    tui.type("i")
    tui.type("second would-be prompt")
    tui.send("\r")
    text = tui.wait_text("A prompt is already queued")
    refused = "A prompt is already queued" in text
    check(
        "a second queue attempt refuses with the TS wording",
        refused,
        text[-400:],
    )

    check(
        "refusing a second prompt leaves the draft in the composer",
        "second would-be prompt" in text,
        text[-600:],
    )

    # Stash the unsent draft from the still-open composer before inspecting
    # the queue. Ctrl+C would stop the active run.
    tui.send("\x13")  # Ctrl+S
    text = tui.wait_text("Stashed.")
    check("the refused draft can still be stashed", "Stashed." in text, text[-400:])

    # --- /queue overlay shows the pending text --------------------------------
    tui.type("/queue")
    tui.send("\r")
    text = tui.wait_text("Pending: queued follow-up probe")
    check(
        "the queue surface carries the pending text verbatim",
        "Pending: queued follow-up probe" in text,
        text[-500:],
    )
    tui.send("\x1b")
    tui.pump(0.4)

    # --- the queued prompt sends when the run settles --------------------------
    deadline = time.monotonic() + 45
    sent = False
    while time.monotonic() < deadline:
        tui.pump(0.5)
        text = tui.text()
        if "queued prompt sent" in text or text.count("queued follow-up probe") >= 2:
            sent = True
            break
    check("the queued prompt dispatches when the run stops", sent, tui.text()[-500:])
    # The transcript grows: the follow-up answer eventually streams.
    deadline = time.monotonic() + 45
    answered = False
    while time.monotonic() < deadline:
        tui.pump(0.5)
        text = tui.text()
        # the fixture streams an answer per prompt; two answers means the
        # follow-up ran.
        if text.count("Streamed") >= 2 or "queued follow-up probe" in text and text.count("fixture") >= 2:
            answered = True
            break
    check("the follow-up answer streams after dispatch", answered, tui.text()[-400:])

    # --- /cancel on an empty queue is honest -----------------------------------
    tui.type("i")
    tui.pump(0.3)
    tui.type("/cancel")
    tui.send("\r")
    tui.pump(1.0)
    check(
        "cancel with nothing queued says so honestly",
        "no queued prompt to cancel" in tui.text(),
        tui.text()[-300:],
    )

    # --- /branch: child session, auto-switch, documents snapshot --------------
    # Seed workspace writes first for the snapshot assertion.
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        snap = tui.state() or {}
        docs = snap.get("documents") or {}
        ops = []
        for surface in docs.values():
            ops = surface.get("operations") or []
            break
        if len(ops) >= 2:
            break
        tui.pump(0.4)
    parent_session_count = None
    snap = tui.state() or {}
    sessions_before = len((snap.get("sessions") or []))

    tui.type("i")
    tui.pump(0.3)
    tui.type("/branch")
    tui.send("\r")
    deadline = time.monotonic() + 15
    branched = False
    while time.monotonic() < deadline:
        tui.pump(0.5)
        text = tui.text()
        if "Branch created. Historical tools are not replayed." in text:
            branched = True
            break
    check("the branch notice mirrors TS verbatim", branched, tui.text()[-500:])
    # The child appears in the probe sessions list.
    deadline = time.monotonic() + 10
    child_seen = False
    while time.monotonic() < deadline:
        snap = tui.state() or {}
        sessions_now = len((snap.get("sessions") or []))
        if sessions_now > sessions_before:
            child_seen = True
            break
        tui.pump(0.4)
    check("the child session appears in the probe truth", child_seen,
          "before %s" % sessions_before)
    # Auto-switch: the branch flow sends session.select for the child, the
    # probe documents surface for the child workspace must carry the snapshot.
    deadline = time.monotonic() + 10
    snapshot_ok = False
    detail = ""
    while time.monotonic() < deadline:
        snap = tui.state() or {}
        docs = snap.get("documents") or {}
        surfaces = list(docs.values())
        childish = [surface for surface in surfaces if any(
            op.get("path") == "probe-evidence.md" for op in (surface.get("operations") or [])
        )]
        if len(childish) >= 1 and len(surfaces) >= 2:
            snapshot_ok = True
            detail = "surfaces %d" % len(surfaces)
            break
        detail = "surfaces %d" % len(surfaces)
        tui.pump(0.4)
    check("the branch documents snapshot rides the probe truth", snapshot_ok, detail)

    # --- /resume numeric: reversed-row selection ------------------------------
    tui.type("i")
    tui.pump(0.3)
    tui.type("/resume 1")
    tui.send("\r")
    tui.pump(1.2)
    check(
        "numeric resume selects without an error notice",
        "/resume conversation-number-or-ID" not in tui.text(),
        tui.text()[-300:],
    )
    # Bogus resume: honest notice.
    tui.type("i")
    tui.pump(0.3)
    tui.type("/resume 99")
    tui.send("\r")
    tui.pump(1.0)
    check(
        "an out-of-range resume refuses honestly",
        "/resume conversation-number-or-ID" in tui.text(),
        tui.text()[-300:],
    )

    # --- ctrl+q while idle is the TS no-op, never a hidden submit --------------
    # The session is idle here: TS gates the binding on workbench.running(),
    # so queueing must refuse with the honest notice and NOTHING may dispatch.
    tui.type("i")
    tui.pump(0.3)
    tui.type("idle ctrl-q probe")
    tui.send("\x11")  # Ctrl+Q
    tui.pump(1.0)
    check(
        "ctrl+q while idle refuses with the honest notice",
        "No run is active" in tui.text(),
        tui.text()[-400:],
    )
    tui.pump(1.5)
    # The composer is a bordered box: everything above its top rail (the
    # lowest rounded corner) is the transcript region, inside the
    # box the unsubmitted draft legitimately waits. A hidden submit lands
    # the text above the rail.
    lines = tui.text().split("\n")
    # The lowest box top on screen is the composer's.
    rail = next(
        (i for i in range(len(lines) - 1, -1, -1) if "\u256d" in lines[i]),
        len(lines),
    )
    leaked = "idle ctrl-q probe" in "\n".join(lines[:rail])
    check(
        "the idle ctrl+q draft never dispatches as a hidden submit",
        not leaked,
        "draft text appeared in the transcript",
    )
    tui.send("\x1b")
    tui.pump(0.3)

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
print("PASS: r28 conversation surfaces over the wire, production chain PTY", flush=True)
sys.exit(0)
