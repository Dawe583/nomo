#!/usr/bin/env python3
"""r41 PTY verification: the client-local batch in the production Rust
client chain.

The fixture answers the first prompt with a markdown checklist (two open,
one done, plus a fenced item that must not count). /todos opens the panel
with the honest counts and the checkbox rows; Ctrl+O cycles the activity
mode with the TS notice; a follow-up prompt resets the checklist wholesale
exactly like TS. q exits clean.
"""

import fcntl
import importlib.util
import json
import os
import pty
import re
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
spec = importlib.util.spec_from_file_location("nomo_r41_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r41-case-"))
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
        argv = [
            "node",
            "--import",
            str(module.FIXTURE_PATH),
            "packages/cli/bin/nomo.mjs",
            "tui",
            "--frontend",
            "rust",
        ]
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
        # The first frame is written in several terminal chunks: wait for
        # the booted welcome frame, not the activity strip, which paints
        # only once the transcript holds activity.
        if (
            "waiting for snapshot" not in tui.text()
            and "no active session" in tui.text()
            and "Start a conversation" in tui.text()
        ):
            booted = True
            break
    check("client booted and painted", booted, tui.dump()[-800:])

    check(
        "the welcome frame paints its first-prompt guidance",
        "Start a conversation" in tui.text() and "Write a prompt" in tui.text(),
        tui.dump()[:600],
    )

    # --- the fixture checklist prompt --------------------------------------
    tui.type("i")
    tui.pump(0.4)
    tui.type("CHECKLIST please")
    tui.pump(0.3)
    tui.send("\r")
    answered = wait_for(
        tui,
        lambda: "write the migration plan" in tui.text(),
        20,
        "the checklist answer streaming in",
    )
    check(
        "the fixture checklist answer landed in the transcript",
        answered,
        tui.dump()[-1200:],
    )

    # The activity strip legend paints once the transcript holds activity.
    check(
        "the activity strip legend paints above the transcript",
        "user" in tui.text() and "gap 5m+" in tui.text(),
        tui.dump()[:600],
    )

    # --- /todos shows the honest counts and rows ----------------------------
    tui.pump(0.6)
    tui.type("i")
    tui.pump(0.3)
    tui.command("/todos")
    opened = wait_for(
        tui,
        lambda: "TODOS" in tui.text(),
        10,
        "the todos panel opening",
    )
    check("/todos opens the panel", opened, tui.dump()[-1200:])
    text = tui.text()
    check(
        "the panel carries honest open/done counts",
        "2 open, 1 done" in text,
        tui.dump()[-1200:],
    )
    check(
        "the open rows carry the box glyph",
        "[ ] write the migration plan" in text,
        tui.dump()[-1200:],
    )
    check(
        "the done row carries the check",
        "[x]" in text and "read the brief" in text,
        tui.dump()[-1200:],
    )
    check(
        "the fenced item never counts",
        "inside the fence" not in text,
        tui.dump()[-1200:],
    )
    check(
        "the panel names the markdown source",
        "markdown source" in text,
        tui.dump()[-1200:],
    )

    # j/k scroll without closing, Esc closes.
    tui.type("j")
    tui.pump(0.4)
    check(
        "j scrolls without closing the panel", "TODOS" in tui.text(), tui.dump()[-800:]
    )
    tui.send("\x1b")
    tui.pump(0.5)
    check("Esc closes the todos panel", "TODOS" not in tui.text(), tui.dump()[-800:])

    # --- Ctrl+O cycles the activity mode with the TS notice -----------------
    tui.send("\x0f")  # Ctrl+O
    tui.pump(0.6)
    check(
        "Ctrl+O cycles the activity mode with the TS notice",
        "Agent activity: expanded." in tui.text(),
        tui.dump()[-800:],
    )
    tui.send("\x0f")
    tui.pump(0.6)
    check(
        "the second Ctrl+O wraps back to compact",
        "Agent activity: compact." in tui.text(),
        tui.dump()[-800:],
    )
    tui.send("\x0f")
    tui.pump(0.5)

    # --- /expand sets expanded in one direction -----------------------------
    tui.type("i")
    tui.pump(0.3)
    tui.command("/expand")
    tui.pump(0.8)
    check(
        "/expand sets expanded with the TS notice",
        "Agent activity: expanded." in tui.text(),
        tui.dump()[-800:],
    )

    # --- a follow-up prompt resets the checklist wholesale ------------------
    tui.type("i")
    tui.pump(0.3)
    tui.type("hello again fixture")
    tui.pump(0.3)
    tui.send("\r")
    answered = wait_for(
        tui,
        lambda: "arrived." in tui.text(),
        20,
        "the follow-up answer",
    )
    check("the follow-up answer landed", answered, tui.dump()[-800:])
    tui.type("i")
    tui.pump(0.3)
    tui.command("/todos")
    tui.pump(0.8)
    text = tui.text()
    check(
        "the follow-up user prompt reset the checklist honestly",
        "TODOS" in text and "No checklist in the retained transcript." in text,
        tui.dump()[-1200:],
    )
    tui.send("\x1b")
    tui.pump(0.5)

    # --- q exits clean -------------------------------------------------------
    tui.type("q")
    deadline = time.monotonic() + 8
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
print(
    "r41 PASS: todos extraction, expand machine, activity strip, PTY verified",
    flush=True,
)
