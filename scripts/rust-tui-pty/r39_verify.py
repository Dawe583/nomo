#!/usr/bin/env python3
"""r39 PTY verification: the /diff interactive viewer wire surface in the
production Rust client chain.

The fixture seeds two writes to probe-evidence.md through the genuine
editDocument mutation path, so the open-operations list carries two entries.
/diff opens the review at the first open operation with the lazy
documents.diff payload: the DIFF header, the Myers hunks and the verbatim
footer hints. /diff-next advances to the second operation re-querying the
payload, space toggles the cursor hunk's staged flag visibly, a clears all
staged hunks visibly, Esc closes the review, and q exits clean.
"""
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
spec = importlib.util.spec_from_file_location("nomo_r39_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r39-case-"))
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
            # Seeds two workspace writes through the real editDocument path,
            # the two open operations the review steps through.
            "NOMO_FIXTURE_LEDGER_SEED": "1",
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

    def probe_operations(self):
        snapshot = self.state() or {}
        for workspace, surface in (snapshot.get("documents") or {}).items():
            return surface.get("operations") or []
        return []

    def poll(self):
        done, status = os.waitpid(self.pid, os.WNOHANG)
        if not done:
            return None
        if os.WIFEXITED(status):
            return os.WEXITSTATUS(status)
        return -1

    def dump(self):
        return "\n".join("%2d|%s" % (i, l) for i, l in enumerate(self.screen.lines()))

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


def wait_for(tui, predicate, seconds, what):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if predicate():
            return True
    print("TIMEOUT waiting for %s; tail=%s" % (what, tui.dump()[-1000:]), flush=True)
    return False


tui = ForkTui(150, 44)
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

    # A session must exist before the ledger seeding lands.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello diff review")
    tui.pump(0.3)
    tui.send("\r")

    # Seeding is async: wait until the probe carries both seeded writes
    # before any interaction, mirroring the r31 driver's discipline.
    deadline = time.monotonic() + 15
    seeded = []
    while time.monotonic() < deadline:
        seeded = [op for op in tui.probe_operations() if op.get("path") == "probe-evidence.md"]
        if len(seeded) >= 2:
            break
        tui.pump(0.4)
    check("the probe sees two seeded open operations", len(seeded) >= 2,
          "ops=%s" % str(tui.probe_operations())[:300])
    # Idle the session so nothing races the review keys.
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        sessions = tui.state().get("sessions") or []
        if sessions and all(row.get("status") != "running" for row in sessions):
            break
        tui.pump(0.4)
    tui.pump(0.5)

    # --- /diff opens the review at the first open operation ------------------
    tui.type("i")
    tui.pump(0.3)
    tui.command("/diff")
    opened = wait_for(
        tui,
        lambda: "DIFF 1 of 2:" in tui.text(),
        20, "the diff review opening",
    )
    check("/diff opens showing the DIFF header for operation 1 of 2", opened,
          tui.dump()[-1200:])
    text = tui.text()
    check("the header carries the path and kind verbatim",
          "probe-evidence.md (write" in text, text[-600:])
    check("the Myers hunk rows render with the @@ line numbers",
          "@@ -" in text and "@@" in text, text[-800:])
    check("the hunk rows carry the staged mark",
          "[x]" in text, text[-800:])
    check("the hunk rows carry the cursor mark",
          ">>" in text, text[-800:])
    check("the removal and addition rows carry their sigils",
          "-seeded ledger write one" in text or "+seeded ledger write two" in text
          or "-seeded ledger write" in text or "+seeded ledger write" in text,
          text[-1000:])
    check("the TS footer hints ride verbatim",
          "Esc closes diff review." in text
          and "/diff-next steps to the next outstanding operation." in text
          and "/undo ID for reviewed Undo of one operation." in text
          and "a sets all hunks staged; when all are staged, it clears them." in text,
          text[-1000:])
    check("no loading row lingers after the answer landed",
          "loading diff" not in text, text[-400:])

    # space toggles the cursor hunk's staged flag visibly: [x] becomes [ ].
    tui.type(" ")
    toggled = wait_for(
        tui,
        lambda: "[ ]" in tui.text(),
        8, "the space toggle",
    )
    check("space toggles the cursor hunk staged flag visibly", toggled,
          tui.dump()[-1000:])

    # a sets all staged again (not all staged after the toggle, so it sets).
    tui.type("a")
    restaged = wait_for(
        tui,
        lambda: "[ ]" not in tui.text(),
        8, "the a restage",
    )
    check("a sets all hunks staged when not all are staged", restaged,
          tui.dump()[-1000:])

    # a again: all staged means the gesture clears them all.
    tui.type("a")
    cleared = wait_for(
        tui,
        lambda: "[ ]" in tui.text(),
        8, "the a clear",
    )
    check("a clears all hunks when all are staged", cleared, tui.dump()[-1000:])
    tui.type("a")
    wait_for(tui, lambda: "[ ]" not in tui.text(), 8, "restore staged")

    # --- /diff-next advances to the second open operation --------------------
    tui.type("i")
    tui.pump(0.3)
    tui.command("/diff-next")
    advanced = wait_for(
        tui,
        lambda: "DIFF 2 of 2:" in tui.text(),
        20, "the second operation's diff",
    )
    check("/diff-next advances to DIFF 2 of 2", advanced, tui.dump()[-1200:])
    text2 = tui.text()
    check("the second operation re-queries the lazy payload",
          "loading diff" not in text2 and "@@" in text2,
          text2[-800:])

    # A second /diff-next wraps modulo the open list back to operation 1.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/diff-next")
    wrapped = wait_for(
        tui,
        lambda: "DIFF 1 of 2:" in tui.text(),
        20, "the wrap to the first operation",
    )
    check("/diff-next wraps modulo the open list back to DIFF 1 of 2", wrapped,
          tui.dump()[-1200:])

    # Esc closes the review back to the chat/documents context.
    tui.send("\x1b")
    closed = wait_for(
        tui,
        lambda: "DIFF 1 of 2:" not in tui.text() and "Esc closes diff review" not in tui.text(),
        8, "the review close",
    )
    check("Esc closes the viewer", closed, tui.dump()[-1000:])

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
print("PASS: r39 diff viewer wire surface, production chain PTY", flush=True)
sys.exit(0)
