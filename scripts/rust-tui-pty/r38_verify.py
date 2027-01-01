#!/usr/bin/env python3
"""r38 PTY verification: the /retry mutation surface in the production
Rust client chain. A prompt answers, /retry branches at the last user
event, the RETRY IN A NEW BRANCH confirmation appears, y submits the fixed
TS prompt to the CHILD session; the decline path (Esc) leaves the branch
without any further submission."""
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
spec = importlib.util.spec_from_file_location("nomo_r38_base", BASE)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

Screen = module.Screen
ROOT = module.ROOT

RETRY_TEXT = "Respond to the preceding user message. Inspect existing documents before making changes."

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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r38-case-"))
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
            # The branch's child workspace carries its own ledger, and the
            # first turn inside it reads the chain for promoted skills.
            # Verification needs a key, and the key exists only once any
            # evidence was ever committed: the genuine ledger seeding is
            # exactly that commit, through the real mutation path.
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
    print("TIMEOUT waiting for %s; state=%s" % (what, str(tui.state())[:500]), flush=True)
    return False


def retry_prompt_count(state):
    total = 0
    for session in state.get("sessions") or []:
        total += sum(1 for prompt in session.get("fresh_prompts") or [] if prompt == RETRY_TEXT)
    return total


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

    # First prompt answers on the original session.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello fixture")
    tui.pump(0.3)
    tui.send("\r")
    answered = wait_for(
        tui,
        lambda: tui.state().get("sessions") and tui.state()["sessions"][0].get("answers"),
        55, "first answer",
    )
    check("fixture session created and answered", bool(answered),
          "state=%s" % str(tui.state())[:300])
    parent_id = (tui.state().get("sessions") or [{}])[0].get("id", "")
    check("parent session id captured", bool(parent_id), str(tui.state())[:200])
    idle = wait_for(
        tui,
        lambda: (tui.state().get("sessions") or [{}])[0].get("status") != "running",
        30, "session idle",
    )
    check("session idle before retry", bool(idle), str(tui.state())[:300])
    tui.pump(0.5)

    # /retry bare: branches at the last user event, the confirmation opens.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/retry")
    overlay = wait_for(
        tui, lambda: "RETRY IN A NEW BRANCH" in tui.text(), 25, "retry overlay",
    )
    check("retry confirmation overlay appears with the TS title", overlay,
          tui.dump()[-1400:])
    text = tui.text()
    check("overlay carries the TS lines verbatim",
          "The model will respond to the previous prompt again." in text
          and "Current documents are copied." in text
          and "Historical tools are not replayed." in text,
          tui.dump()[-1400:])
    branched = wait_for(
        tui, lambda: len(tui.state().get("sessions") or []) >= 2, 20, "child session",
    )
    check("child session exists in the fixture probe", branched,
          "state=%s" % str(tui.state())[:400])
    rows = tui.state().get("sessions") or []
    child_ids = [row["id"] for row in rows if row.get("id") != parent_id]
    child_id = child_ids[0] if child_ids else ""
    check("child session id distinct from parent", bool(child_id),
          "rows=%s" % str(rows)[:300])

    # y confirms: the fixed TS prompt lands on the CHILD session.
    tui.type("y")
    submitted = wait_for(
        tui,
        lambda: any(
            RETRY_TEXT in (row.get("fresh_prompts") or [])
            for row in tui.state().get("sessions") or []
            if row.get("id") == child_id
        ),
        35, "retry prompt on child",
    )
    check("the fixed TS retry prompt lands in the probe on the child session id",
          submitted, "state=%s" % str(tui.state())[:500])
    check("the retry prompt never lands on the parent",
          not any(
              RETRY_TEXT in (row.get("fresh_prompts") or [])
              for row in tui.state().get("sessions") or []
              if row.get("id") == parent_id
          ),
          str(tui.state())[:400])

    # Child session selected end-to-end: a plain operator prompt after the
    # retry lands on the child, never the parent.
    answered_retry = wait_for(
        tui,
        lambda: any(
            row.get("id") == child_id and row.get("answers")
            for row in tui.state().get("sessions") or []
        ),
        55, "child answer",
    )
    check("the child session answers the retry prompt", bool(answered_retry),
          str(tui.state())[:400])
    wait_for(
        tui,
        lambda: all(
            row.get("status") != "running"
            for row in tui.state().get("sessions") or []
        ),
        30, "child idle",
    )
    tui.pump(0.5)
    tui.type("i")
    tui.pump(0.3)
    tui.type("post retry hello")
    tui.pump(0.3)
    tui.send("\r")
    landed = wait_for(
        tui,
        lambda: any(
            "post retry hello" in (row.get("fresh_prompts") or [])
            for row in tui.state().get("sessions") or []
            if row.get("id") == child_id
        ),
        35, "operator prompt on child",
    )
    check("child session is the selected session after the retry",
          bool(landed), str(tui.state())[:500])

    # The decline path: a second /retry, Esc, no second retry prompt anywhere.
    wait_for(
        tui,
        lambda: all(
            row.get("status") != "running"
            for row in tui.state().get("sessions") or []
        ),
        30, "idle before second retry",
    )
    tui.pump(0.5)
    tui.type("i")
    tui.pump(0.3)
    tui.command("/retry")
    overlay2 = wait_for(
        tui, lambda: "RETRY IN A NEW BRANCH" in tui.text(), 25, "second overlay",
    )
    check("second retry confirmation overlay appears", overlay2, tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(1.0)
    check("Esc closes the overlay", "RETRY IN A NEW BRANCH" not in tui.text(),
          tui.dump()[-1200:])
    time.sleep(2.0)
    tui.pump(1.0)
    check("no second retry prompt in the probe after the decline",
          retry_prompt_count(tui.state()) == 1,
          "count=%d state=%s" % (retry_prompt_count(tui.state()), str(tui.state())[:500]))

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
print("PASS: r38 retry mutation surface, production chain PTY", flush=True)
sys.exit(0)
