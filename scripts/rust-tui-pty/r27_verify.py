#!/usr/bin/env python3
"""r27 PTY verification: rewind/recovery over the wire in the
production Rust client chain.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

Checks: no frame overflow; client booted and painted; the seeded writes appear in the documents panel; the selected row carries the full operation id; the probe sees the seeded operations; the recovery preview overlay opens with the plan; the recovery outcome surface renders; the workspace probe reflects the reversal; the read-only recovery status surface opens; q exits the client; exit code 0; q rc 0, restore sequence.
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r27-case-"))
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

    # Start a session, the fixture seeds two workspace writes.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello terminal")
    tui.send("\r")
    deadline = time.monotonic() + 40
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "Streamed" in tui.text() or "sess-" in tui.text():
            break
    tui.pump(1.0)

    # Probe truth first: the operations must BOTH be on the wire before the
    # panel opens, because the panel's default selection initializes once at
    # open time and does not re-target when a later write arrives. Opening the
    # panel after this wait is what keeps the selected row the true newest
    # seeded write instead of whichever write happened to be present first.
    def probe_ops():
        snap = tui.state() or {}
        docs = snap.get("documents") or {}
        for workspace, surface in docs.items():
            return surface.get("operations") or []
        return []
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        ops_now = probe_ops()
        if len([op for op in ops_now if op.get("path") == "probe-evidence.md"]) >= 2:
            break
        tui.pump(0.4)

    # Wait for the seeded operations over the wire.
    tui.type("D")
    deadline = time.monotonic() + 20
    seeded = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        if "probe-evidence.md" in tui.text():
            seeded = True
            break
    check("the seeded writes appear in the documents panel", seeded, tui.text()[-400:])

    # The full operation id rides the selected row, the rewind workflow's
    # exact identity. The default selection is the newest operation.
    deadline = time.monotonic() + 10
    operation_id = None
    while time.monotonic() < deadline:
        tui.pump(0.3)
        for line in tui.text().splitlines():
            if "    id " in line and "/rewind" in line:
                segment = line.split("    id ", 1)[1].strip()
                operation_id = segment.split(" ")[0]
                break
        if operation_id:
            break
    check("the selected row carries the full operation id", bool(operation_id), tui.text()[-400:])
    tui.send("\x1b")
    tui.pump(0.5)

    # Probe truth before rewind: which operations exist.
    deadline = time.monotonic() + 12
    before_ops = []
    seeded_ops = []
    while time.monotonic() < deadline:
        before_ops = probe_ops()
        seeded_ops = [op for op in before_ops if op.get("path") == "probe-evidence.md"]
        if len(seeded_ops) >= 2:
            break
        tui.pump(0.4)
    check("the probe sees the seeded operations", len(seeded_ops) >= 2, str(len(before_ops)))
    # The selected operation is the newest, the second seeded write.
    newest = seeded_ops[-1] if seeded_ops else {}
    if operation_id:
        check(
            "the selected operation IS the newest seeded write",
            newest.get("id") == operation_id,
            "panel %s probe %s" % (operation_id, newest.get("id")),
        )

    # --- /rewind with the operation id: the plan preview overlay ------------
    tui.type("i")
    tui.pump(0.4)
    tui.type("/rewind %s" % (operation_id or "op-none"))
    tui.send("\r")
    deadline = time.monotonic() + 15
    preview = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        text = tui.text()
        if "RECOVERY PREVIEW" in text and "Plan digest:" in text:
            preview = True
            break
    check("the recovery preview overlay opens with the plan", preview, tui.text()[-600:])
    check(
        "the plan names the target operation",
        operation_id is not None and operation_id in tui.text(),
        tui.text()[-500:],
    )
    check(
        "the no-automatic-retry contract copy rides the preview",
        "No automatic retry or historical tool replay" in tui.text(),
        "",
    )
    check(
        "the footer guides the confirmation",
        "y confirms" in tui.text(),
        "",
    )

    # --- y confirms: the outcome surface ------------------------------------
    tui.type("y")
    deadline = time.monotonic() + 20
    outcome = False
    while time.monotonic() < deadline:
        tui.pump(0.5)
        text = tui.text()
        if "RECOVERY RESULT" in text and "status:" in text:
            outcome = True
            break
    check("the recovery outcome surface renders", outcome, tui.text()[-600:])
    text = tui.text()
    check(
        "the outcome reports a real runtime verdict",
        any(verdict in text for verdict in ["status: restored", "status: partial", "status: paused", "status: conflict"]),
        text[-400:],
    )
    check(
        "the outcome is never falsely unconfirmed on a clean apply",
        "RECOVERY OUTCOME UNCONFIRMED" not in text,
        "",
    )
    check(
        "the reconciliation guidance rides the outcome",
        "No automatic retry. Unknown outcomes require reconciliation." in text,
        "",
    )
    tui.send("\x1b")
    tui.pump(0.5)

    # --- the workspace probe reflects the reversal ---------------------------
    deadline = time.monotonic() + 14
    reversed_ok = False
    detail = ""
    while time.monotonic() < deadline:
        tui.pump(0.3)
        ops = probe_ops()
        target = [op for op in ops if op.get("id") == operation_id]
        undo_rows = [op for op in ops if op.get("kind") == "undo"]
        # The reversal is honest either way the evidence lands: a signed undo
        # row naming the target, or the target settling to kept.
        if ops and target and (
            any(row.get("undoes") == operation_id for row in undo_rows)
            or target[0].get("recoverable") == "kept"
        ):
            reversed_ok = True
            detail = "undos=%d target=%s" % (len(undo_rows), target[0].get("recoverable"))
            break
        detail = "ops=%d undos=%d target=%s" % (
            len(ops), len(undo_rows),
            target[0].get("recoverable") if target else "missing",
        )
    check("the workspace probe reflects the reversal", reversed_ok, detail)

    # --- /recovery job refreshes status read-only ----------------------------
    # The job id is client-minted; the notice pipeline tracked it. The
    # operator-facing flow: /recovery needs the id. Extract it from the
    # probe-free surface: it was in the preview line "Job: ...". Since the
    # overlay is closed, use the job that the client minted, replay a plan
    # line scrape: the transcript surface doesn't carry it. Honest approach:
    # the driver asserts the read-only surface using the LAST job id the
    # client remembers (bare /recovery falls back to it).
    tui.type("i")
    tui.pump(0.4)
    tui.type("/recovery")
    tui.send("\r")
    deadline = time.monotonic() + 12
    status_ok = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        text = tui.text()
        if "RECOVERY STATUS" in text:
            status_ok = True
            break
        if "select a conversation" in text.lower() or "job-ID" in text:
            break
    check("the read-only recovery status surface opens", status_ok, tui.text()[-500:])
    if status_ok:
        check(
            "the status surface has no apply keys",
            "y confirms" not in tui.text(),
            "",
        )
        check(
            "the read-only copy rides",
            "Read-only refresh" in tui.text(),
            "",
        )
    tui.send("\x1b")
    tui.pump(0.5)

    # --- /rewind bare: guidance, never a fake plan ---------------------------
    tui.type("i")
    tui.pump(0.4)
    tui.type("/rewind")
    tui.send("\r")
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "explicit operation ids" in tui.text():
            break
    check(
        "bare rewind guides honestly",
        "explicit operation ids" in tui.text(),
        tui.text()[-400:],
    )
    check(
        "bare rewind never opens a preview",
        "RECOVERY PREVIEW" not in tui.text(),
        "",
    )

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
print("PASS: r27 rewind/recovery over the wire, production chain PTY", flush=True)
sys.exit(0)
