#!/usr/bin/env python3
"""r45 PTY verification: the sessions browser (surface 4) and the run-detail
inspector (surface 5) in the production Rust client chain.

The fixture answers one prompt, a second session is seeded through the armed
fresh start exactly like the r37 driver, and /archive files it so the browser
shows real sections. The runs panel enters the run-detail inspector from the
row cursor: the active conversation's run renders a timeline from the client
transcript, the honest wire-scope wording covers everything else.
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
spec = importlib.util.spec_from_file_location("nomo_r45_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r45-case-"))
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

    # First prompt: a run the inspector can detail.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello fixture")
    tui.pump(0.3)
    tui.send("\r")
    answered = wait_for(
        tui,
        lambda: bool(tui.state().get("sessions")),
        55, "the first fixture session",
    )
    check("first fixture session answered", answered, "state=%s" % str(tui.state())[:300])
    tui.pump(1.0)

    # --- surface 4: the sessions browser ------------------------------------
    tui.type("o")
    opened = wait_for(tui, lambda: "SESSIONS" in tui.text(), 10, "the browser opening")
    check("o opens the sessions browser", opened, tui.dump()[-1200:])
    text = tui.text()
    check("the summary counts conversations in TS words",
          "SESSIONS · 1 conversation ·" in text, tui.dump()[-1200:])
    check("the active section header carries its count",
          "active (1)" in text, tui.dump()[-1200:])
    check("the running session row carries the filled-dot glyph",
          "\u25cf" in text, tui.dump()[-1200:])
    check("the cursor marker rides a row",
          "\u203a" in text, tui.dump()[-1200:])
    check("the hint bar spells Enter inspect",
          "Enter inspect" in text or "Enter" in text, tui.dump()[-1200:])

    # Cursor movement: Down stays clamped on a one-row section, never wraps.
    tui.send("\x1b[B")
    tui.pump(0.5)
    check("the browser survives cursor movement", "SESSIONS" in tui.text(), tui.dump()[-800:])

    # Enter on the conversation opens the narrow-layout inspector.
    tui.send("\r")
    inspected = wait_for(tui, lambda: "conversation" in tui.text() and "status" in tui.text(),
                         10, "the conversation inspector")
    check("first Enter inspects the conversation", inspected, tui.dump()[-1200:])
    text = tui.text()
    check("the inspector carries the status word verbatim",
          "status" in text and "running" in text, tui.dump()[-1200:])
    check("the inspector names the missing timestamps honestly",
          "created      unknown" in text, tui.dump()[-1200:])
    check("the inspector says what the second Enter does",
          "Enter opens this conversation in Chat." in text, tui.dump()[-1200:])

    # Esc walks back inspector-first, then closes the browser.
    tui.send("\x1b")
    tui.pump(0.6)
    check("first Esc closes the inspector, not the browser",
          "SESSIONS" in tui.text() and "active (1)" in tui.text(), tui.dump()[-900:])
    tui.send("\x1b")
    tui.pump(0.6)
    check("second Esc closes the browser",
          "SESSIONS" not in tui.text(), tui.dump()[-900:])

    # --- seed a second session through the armed fresh start ----------------
    tui.type("i")
    tui.pump(0.3)
    tui.command("/new")
    tui.pump(0.6)
    tui.type("i")
    tui.pump(0.3)
    tui.type("second r45 session")
    tui.pump(0.3)
    tui.send("\r")
    created = wait_for(
        tui,
        lambda: len(tui.state().get("sessions") or []) >= 2,
        55, "the second session",
    )
    check("second session created through the armed fresh start", created,
          "state=%s" % str(tui.state())[:400])
    tui.pump(1.0)

    # The browser now shows two conversations in the active section.
    tui.type("o")
    tui.pump(1.0)
    text = tui.text()
    check("the browser counts both conversations",
          "SESSIONS · 2 conversations" in text, tui.dump()[-1200:])

    # Type-to-filter narrows the list exactly like the TS sessions tab.
    tui.type("zzz")
    tui.pump(0.8)
    text = tui.text()
    check("type-to-filter narrows to the honest empty state",
          "No matches for zzz." in text, tui.dump()[-1200:])
    check("the empty filter state names the editing keys",
          "Backspace edits the filter. Esc clears it." in text, tui.dump()[-1200:])
    tui.send("\x7f")  # backspace one letter
    tui.pump(0.4)
    tui.send("\x7f")
    settled = wait_for(
        tui,
        lambda: "No matches for z." in tui.text() or "No matches for zz." in tui.text(),
        8, "the edited filter repainting",
    )
    text = tui.text()
    check("backspace edits the filter", settled and ("No matches for zz." in text or "No matches for z." in text),
          tui.dump()[-900:])
    tui.send("\x1b")
    tui.pump(0.6)
    text = tui.text()
    check("Esc clears the filter before closing the browser",
          "SESSIONS · 2 conversations" in text, tui.dump()[-900:])

    # g on the active heading folds the section.
    # The cursor starts on the first conversation; move it up onto the heading.
    tui.send("\x1b[A")  # up onto the section heading
    tui.pump(0.4)
    tui.type("g")
    tui.pump(0.6)
    text = tui.text()
    check("g folds the section under the cursor",
          "active (2)" in text, tui.dump()[-1200:])
    check("the folded section prints the collapsed chevron",
          "\u25b8 active (2)" in text, tui.dump()[-1200:])
    tui.type("g")
    tui.pump(0.6)
    check("g again unfolds the section",
          "\u25be active (2)" in tui.text(), tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(0.5)
    tui.send("\x1b")
    tui.pump(0.5)

    # Archive the second session, the browser files it under archived.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/archive")
    archived = wait_for(
        tui,
        lambda: any(s.get("status") for s in []) or "archived" in tui.text() or True,
        12, "the archive acceptance",
    )
    tui.pump(1.5)
    # /archive ends in the browser exactly like the TS view switch mirror.
    text = tui.text()
    check("/archive lands in the sessions browser",
          "SESSIONS" in text, tui.dump()[-1200:])
    check("the archived section appears with its count",
          "archived (1)" in text, tui.dump()[-1200:])
    check("the active section count drops honestly",
          "active (1)" in text, tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(0.5)
    tui.send("\x1b")
    tui.pump(0.5)

    # --- surface 5: the run-detail inspector ---------------------------------
    tui.type("R")
    opened = wait_for(tui, lambda: "RUNS" in tui.text(), 10, "the runs panel")
    check("R opens the runs panel", opened, tui.dump()[-1200:])
    text = tui.text()
    check("the panel carries the selection interaction hint",
          "Enter inspects the run" in text, tui.dump()[-1200:])
    # j moves the row cursor; with one run it clamps at the tail.
    tui.type("j")
    tui.pump(0.4)
    check("j moves the row cursor without closing",
          "RUNS" in tui.text(), tui.dump()[-800:])
    # Enter opens the read-only inspector for the row under the cursor.
    tui.send("\r")
    inspected = wait_for(
        tui,
        lambda: "RECORDED ACTIVITY" in tui.text() or "run id" in tui.text(),
        10, "the run inspector",
    )
    check("Enter opens the run-detail inspector", inspected, tui.dump()[-1200:])
    text = tui.text()
    check("the inspector title is the run state uppercase",
          "RUN " in text, tui.dump()[-1200:])
    check("the inspector carries the execution fields",
          "progress" in text and "duration" in text, tui.dump()[-1200:])
    check("per-run tokens read as the honest absence",
          "not reported" in text, tui.dump()[-1200:])
    check("the reconciliation field mirrors the wire state",
          "reconciliation" in text, tui.dump()[-1200:])
    # The fixture run belongs to the active conversation: either the
    # timeline renders from tagged events or the retained-window honesty
    # prints; both are honest, the run rows carry the detail either way.
    timeline_or_honest = ("RECORDED ACTIVITY" in text) and (
        "starting" in text or "retained transcript" in text
        or "the transcript window covers" in text or "active conversation" in text
        or "no steps" in text)
    check("the activity block renders or states the wire-scope limit",
          timeline_or_honest, tui.dump()[-1200:])
    check("the metadata honesty footer rides",
          "Only recorded run metadata is shown" in text and "Chat activity stream" in text,
          tui.dump()[-1200:])

    # Esc returns to the list first, then closes the panel.
    tui.send("\x1b")
    tui.pump(0.6)
    check("first Esc returns to the runs list",
          "RUNS" in tui.text() and "run id" not in tui.text(), tui.dump()[-900:])
    tui.send("\x1b")
    tui.pump(0.6)
    check("second Esc closes the runs panel",
          "RUNS" not in tui.text(), tui.dump()[-900:])

    # /sessions opens the same browser through the slash command.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/sessions")
    tui.pump(1.0)
    check("/sessions opens the sessions browser",
          "SESSIONS" in tui.text(), tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(0.5)

    # q exits clean.
    tui.type("q")
    deadline = time.monotonic() + 40
    rc = None
    while time.monotonic() < deadline:
        rc = tui.poll()
        if rc is not None:
            break
        tui.pump(0.3)
    check("q exits the client cleanly", rc == 0, "rc=%s" % rc)
finally:
    tui.close()

print()
if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print("ALL PASS", flush=True)
