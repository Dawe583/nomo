#!/usr/bin/env python3
"""Throwaway r23a PTY verification: workspace undo over the wire in the
production Rust client chain, the first mutation wave. pty.fork() gives
the chain a controlling terminal, subprocess start_new_session alone does
not, and the Rust client needs /dev/tty for raw mode and input.

The flow under test: two seeded workspace writes (real editDocument path,
signed evidence) → D opens the documents panel → u requests an undo
preview → the confirmation overlay shows the reversal diff → y applies →
the undo row appears in the republished panel and the workspace probe
reports the undo truth. Esc cancels, settled operations refuse honestly,
and the undo row itself cannot be undone."""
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r23a-case-"))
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

    # Submit one prompt so a session exists: the fixture seeds two writes
    # to probe-evidence.md through the real editDocument path once the
    # session is idle. The seed writes carry genuine signed evidence, which
    # is exactly what undoPreview verifies against.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello fixture")
    tui.pump(0.3)
    tui.send("\r")
    operations = tui.wait_operations(2, timeout=40)
    check("two seeded writes in workspace truth", len(operations) >= 2,
          "operations=%r" % operations)
    seeded = len(operations) >= 2
    if seeded:
        kinds = [op.get("kind") for op in operations[:2]]
        check("both seeds are writes", kinds == ["write", "write"], "kinds=%r" % kinds)

    # --- Esc cancel path first: nothing may mutate -------------------------
    tui.type("D")
    deadline = time.monotonic() + 15
    panel = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "DOCUMENTS" in tui.text():
            panel = True
            break
    check("D opens the documents panel", panel, tui.dump()[-1200:])
    check("panel shows the seeded operations", "probe-evidence.md" in tui.text(),
          tui.dump()[-1200:])
    check("undo footer guides the flow", "u undo preview" in tui.text(),
          tui.dump()[-1200:])

    # selection cursor visible on the newest operation row
    check("selection cursor visible", "\u25b8" in tui.text() or "▸" in tui.text(),
          tui.dump()[-1200:])

    # u previews the selected (newest, recoverable) operation
    tui.type("u")
    deadline = time.monotonic() + 15
    overlay = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "UNDO probe-evidence.md?" in tui.text():
            overlay = True
            break
    check("u opens the undo confirmation overlay", overlay, tui.dump()[-1200:])
    check("overlay shows the reversal diff removal", "-seeded ledger write two" in tui.text(),
          tui.dump()[-1200:])
    check("overlay shows the reversal restoration", "+seeded ledger write one" in tui.text(),
          tui.dump()[-1200:])
    check("overlay footer offers confirm", "y confirm undo" in tui.text(),
          tui.dump()[-1200:])
    tui.assert_frame_fits()

    # Esc cancels: nothing sent, nothing mutated
    tui.send("\x1b")
    tui.pump(1.0)
    check("Esc closes the overlay", "UNDO probe-evidence.md?" not in tui.text(),
          tui.dump()[-900:])
    check("cancel notice is honest", "undo cancelled" in tui.text(),
          tui.dump()[-900:])
    operations = tui.operations()
    check("no mutation after Esc cancel", len(operations) == 2,
          "operations=%d" % len(operations))

    # --- server-computed refusal: the older write is superseded ------------
    # k moves the cursor to the older write, whose preview the server
    # computes as canApply=false because a newer change exists. The answer
    # surfaces as an honest notice, no dead-end overlay.
    tui.type("k")
    tui.pump(0.5)
    tui.type("u")
    deadline = time.monotonic() + 12
    refused = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "cannot undo" in tui.text() and "Undo refused" in tui.text():
            refused = True
            break
    check("superseded write preview refuses honestly", refused, tui.dump()[-900:])
    check("no overlay for the refused preview", "y confirm undo" not in tui.text(),
          tui.dump()[-900:])
    # j moves back to the newest write for the apply path
    tui.type("j")
    tui.pump(0.5)

    # --- apply path: preview again, y confirms ----------------------------
    tui.type("u")
    deadline = time.monotonic() + 15
    overlay = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "UNDO probe-evidence.md?" in tui.text():
            overlay = True
            break
    check("second preview opens the overlay", overlay, tui.dump()[-1200:])

    tui.type("y")
    deadline = time.monotonic() + 15
    done = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        operations = tui.operations()
        if len(operations) >= 3:
            done = True
            break
    check("undo applied, the operation log grows", done,
          "operations=%r" % [op.get("kind") for op in (tui.operations() or [])])
    if done:
        undo_row = operations[2]
        check("the new row is an undo", undo_row.get("kind") == "undo",
              "row=%r" % undo_row)
        second_write = operations[1]
        check("the undo targets the newest write",
              undo_row.get("undoes") == second_write.get("id"),
              "undoes=%r id=%r" % (undo_row.get("undoes"), second_write.get("id")))
        check("restored content matches seeded write one",
              undo_row.get("after") == "seeded ledger write one",
              "after=%r" % undo_row.get("after"))
        check("settled write reports kept in workspace truth",
              second_write.get("recoverable") == "kept",
              "recoverable=%r" % second_write.get("recoverable"))

    # the acceptance notice surfaces
    deadline = time.monotonic() + 8
    notice = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "undo completed" in tui.text():
            notice = True
            break
    check("acceptance notice surfaces", notice, tui.dump()[-900:])

    # the republished panel carries the undo row, scroll down if the panel
    # is longer than the viewport
    deadline = time.monotonic() + 10
    republished = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        text = tui.text()
        if "undo" in text and "already-undone" in text:
            republished = True
            break
        tui.send("\x1b[6~")  # PageDown inside the panel
    check("republished panel shows the undo row", republished, tui.dump()[-1200:])
    check("republished panel marks the settled write kept", "kept" in tui.text(),
          tui.dump()[-1200:])
    tui.assert_frame_fits()

    # --- settled operations refuse honestly -------------------------------
    # Move the cursor onto the undo row itself (newest operation): u must
    # not send an intent the evidence refuses.
    tui.type("j")
    tui.pump(0.5)
    tui.type("u")
    deadline = time.monotonic() + 5
    refusal = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "cannot themselves be undone" in tui.text():
            refusal = True
            break
    check("undo row refuses honestly", refusal, tui.dump()[-900:])
    operations = tui.operations()
    check("no mutation from the refusal", len(operations) == 3,
          "operations=%d" % len(operations))

    # the overlay never opened for the refusal
    check("no overlay for a refused operation", "y confirm undo" not in tui.text(),
          tui.dump()[-900:])

    # --- /undo slash path ---------------------------------------------------
    tui.send("\x1b")  # close the documents panel
    tui.pump(0.8)
    tui.type("i")
    tui.pump(0.4)
    tui.command("/undo")
    deadline = time.monotonic() + 10
    guidance = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        text = tui.text()
        if "DOCUMENTS" in text and "select an operation" in text:
            guidance = True
            break
    check("/undo opens documents with guidance", guidance, tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(0.6)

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
print("PASS: r23a workspace undo over the wire, production chain PTY", flush=True)
sys.exit(0)
