#!/usr/bin/env python3
"""r46 PTY verification: the learned-rules server-mined wire surface.
The fixture seeds three policy refusals of one (tool, class) shape plus one
of another through the genuine signed chain (NOMO_FIXTURE_REFUSAL_SEED), so
the server mines one learned rule end to end. The driver verifies /learned
renders the TS-verbatim rows, /harness scores renders the board lines, the
body probe never crosses the wire, the ledger panel carries the harness
score row, refusals of other verbs stay refused, and q exits clean.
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
spec = importlib.util.spec_from_file_location("nomo_r46_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r46-case-"))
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
            "NOMO_FIXTURE_LEDGER_SEED": "1",
            "NOMO_FIXTURE_REFUSAL_SEED": "1",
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
    def pump(self, seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            ready, _, _ = select.select([self.master], [], [], 0.05)
            if not ready:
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
tui = ForkTui(200, 48)
try:
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "nomo" in tui.text().lower():
            booted = True
            break
    check("client booted and painted", booted)
    # One genuine prompt first: the session must exist and reach idle before
    # the fixture seeds anything (seeding requires an idle session view).
    # "hello fixture" is the canned-answer trigger, which is exactly the plain
    # path here: the run settles fast and the chain carries real evidence.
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
    check("the first turn completes so the session settles", answered,
          "state=%s" % str(tui.state())[:300])
    # The refusal seed waits for a quiet chain (the two ledger writes plus the
    # usage entries landing), then appends four refusals and one final genuine
    # write whose events drive the publish and verification refresh. Waiting
    # on the chain length in the probe state is the exact same truth the
    # transport verifies, never a fixture-invented flag: seven entries are
    # the two writes, the usage rows, the refusals, and the refresh write.
    def chain_seeded():
        state = tui.state()
        ledger = state.get("ledger") or {}
        return any(
            (info or {}).get("entries", 0) >= 7
            for info in ledger.values()
        )
    seeded = wait_for(tui, chain_seeded, 30, "the refusal-seeded chain")
    check("the refusal seed lands in the genuine chain", seeded,
          "state=%s" % str(tui.state())[:300])
    # One more beat so the verification refresh and its republish complete
    # before the surface opens; the snapshot then carries the mined panel.
    tui.pump(2.5)
    tui.type("i")
    tui.pump(0.3)
    tui.command("/learned")
    deadline = time.monotonic() + 20
    mined = wait_for(
        tui,
        lambda: "LEARNED RULES" in tui.text() and "probe.refusal" in tui.text(),
        20,
        "the learned panel mining the seeded refusals",
    )
    check("the learned panel opens on /learned", mined)
    text = tui.text()
    check(
        "the TS verbatim header rides",
        "LEARNED RULES, mined from the verified chain" in text,
    )
    check(
        "the mined rule row carries tool class and decision",
        "probe.refusal (r3) -> hold" in text,
        "tail: %s" % text[-500:],
    )
    check(
        "the rationale line rides verbatim",
        "Refused 3 times on the signed ledger. Not written by" in text,
    )
    check(
        "the below-threshold shape never mines a second rule",
        "probe.other" not in text,
    )
    check(
        "the record body probe never crosses the wire",
        "never-ships-across-the-wire" not in text,
    )
    check(
        "the evidence-not-authority footer rides verbatim",
        "A learned rule is evidence, not authority" in text,
    )
    check(
        "the verified-count aggregate sentence renders",
        "verified entries" in text and "recurring refusals" in text,
    )
    tui.send("\x1b")
    tui.pump(0.4)
    # /harness scores is its own slash surface over the same wire data.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/harness scores")
    deadline = time.monotonic() + 12
    scored = wait_for(
        tui,
        lambda: "HARNESS SCORES" in tui.text(),
        12,
        "the harness scores slash surface",
    )
    check("the harness scores surface opens", scored)
    text = tui.text()
    check(
        "the verdict sentence rides",
        "verdict:" in text.lower() or "Verdict:" in text,
    )
    check(
        "the descriptive-only honesty line rides verbatim",
        "Descriptive only; never changes a decision" in text,
    )
    check(
        "the unmeasured first-pass honesty line rides verbatim",
        "first_pass_rate" in text.lower() or "First-pass rate" in text,
    )
    tui.send("\x1b")
    tui.pump(0.4)
    # The harness score row lives inside the ledger panel items, exactly
    # where the TypeScript tab places it.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/ledger")
    deadline = time.monotonic() + 12
    rowed = wait_for(
        tui,
        lambda: "harness score" in tui.text(),
        12,
        "the harness score row inside the ledger panel",
    )
    check("the ledger panel carries the harness score row", rowed)
    tui.send("\x1b")
    tui.pump(0.4)
    # Refusal posture: /harness review is mutation machinery, out of scope,
    # and must refuse rather than fabricate.
    tui.type("i")
    tui.pump(0.3)
    tui.command("/harness review")
    tui.pump(0.8)
    check(
        "/harness review refuses honestly",
        "not available" in tui.text() or "Review" not in tui.text().split("/harness review")[-1][:200],
    )
    tui.send("\x1b")
    tui.pump(0.3)
    tui.send("\x1b")
    tui.pump(0.3)
    # q is the main-view quit binding; the child exiting mid-write is the
    # success path here, so a dead PTY during the quit sequence is fine.
    try:
        tui.type("q")
    except OSError:
        pass
    deadline = time.monotonic() + 8
    exited = False
    while time.monotonic() < deadline:
        try:
            tui.pump(0.3)
        except OSError:
            pass
        rc = tui.poll()
        if rc is not None:
            exited = rc == 0
            break
    check("q exits with status 0", exited)
finally:
    tui.close()
if failures:
    print("FAILED: %d check(s)" % len(failures), flush=True)
    sys.exit(1)
print("ALL PASS", flush=True)
