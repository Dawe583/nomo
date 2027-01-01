#!/usr/bin/env python3
"""r44 PTY verification: /revoke-agent in the production Rust client chain.
The bare and refusal paths print the TS verbatim sentences, the confirmation
overlay mirrors the TS copy exactly, n rejects without revocation, y confirms
through the wire intent, the health fail row appears on republish as the
revocation evidence, the double-revoke refuses verbatim, and q exits clean."""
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
spec = importlib.util.spec_from_file_location("nomo_r44_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r44-case-"))
        self.state_path = self.directory / "state.json"
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": str(self.directory),
            "TERM": "xterm-256color",
            "NO_COLOR": "1",
            "NOMO_TUI_MOTION": "0",
            "NOMO_TUI_TYPE_TO_COMPOSE": "0",
            "NOMO_DATA_DIR": str(self.directory / "data"),
            "NOMO_FIXTURE_STATE": str(self.state_path),
            # Deliberately NO NOMO_FIXTURE_HEALTH_SEED: the r44 revocation
            # must be the operator's own gesture, never a pre-seeded one.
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

    def state(self):
        try:
            return json.loads(self.state_path.read_text())
        except Exception:
            return {}

    def dump(self):
        return bytes(self.output).decode("utf-8", "replace")

    def slash(self, command):
        """Type a slash command through the composer exactly like an operator."""
        self.type("i")
        self.pump(0.4)
        self.type(command)
        self.pump(0.2)
        self.send("\r")
        self.pump(0.6)

    def close(self):
        try:
            os.kill(self.pid, signal.SIGHUP)
        except OSError:
            pass
        try:
            os.close(self.master)
        except OSError:
            pass
        shutil.rmtree(self.directory, ignore_errors=True)


def wait_for(tui, needle, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if needle in tui.text():
            return True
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

    # Seed one turn so the session exists and settles idle: the revocation
    # target is this session's own run-scoped agent, exactly the identity
    # the fixture health seed revokes in r35, except here the OPERATOR does
    # it through the wire mutation.
    tui.type("i")
    tui.pump(0.4)
    tui.type("zxqr44turn")
    tui.pump(0.3)
    tui.send("\r")
    answered = wait_for(tui, "arrived", 30)
    check("the seeded turn completes so the session settles", answered, tui.dump()[-400:])
    tui.pump(1.0)

    # 1. bare /revoke-agent refuses with the TS verbatim usage line.
    tui.slash("/revoke-agent")
    check("bare /revoke-agent refuses with the TS usage verbatim",
          "/revoke-agent agent-id" in tui.text(), tui.text()[-300:])

    # 2. an unknown agent refuses with the TS verbatim sentence.
    tui.slash("/revoke-agent agent-zzq-never-existed")
    check("unknown agent refuses verbatim",
          "No local Workbench session uses that agent identity." in tui.text(),
          tui.text()[-300:])

    # 3. discover the session's own agent identity through the health
    # surface: the ok verdict names it verbatim, exactly the surface an
    # operator reads before deciding.
    tui.slash("/health")
    agent_id = None
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        squashed = re.sub(r"\s+", " ", tui.text())
        match = re.search(r"Agent (\S+) is not revoked", squashed)
        if match:
            agent_id = match.group(1).rstrip(";,.")
            break
        tui.pump(0.4)
    check("the health surface names the live agent identity", agent_id is not None,
          tui.text()[-600:])
    tui.send("\x1b")
    tui.pump(0.5)

    if agent_id:
        # 4. /revoke-agent <id> opens the confirmation overlay with the TS
        # verbatim title copy and the consequence rows.
        tui.slash("/revoke-agent %s" % agent_id)
        check("the overlay shows the TS title copy",
              "LOCAL AGENT REVOKE %s?" % agent_id in tui.text(), tui.text()[-700:])
        check("the overlay carries the principal row",
              "Principal: workbench-local" in tui.text(), tui.text()[-700:])
        check("the overlay carries the sessions count sentence",
              re.search(r"Known local sessions: \d+ in \d+ workspace\(s\)\.", tui.text()) is not None,
              tui.text()[-700:])
        # The overlay hard-wraps mid-token at the panel width, so the
        # honest comparison strips whitespace wholesale: the verbatim words
        # survive any wrap position.
        flattened = re.sub(r"[^A-Za-z0-9_,.]", "", tui.text())
        check("the overlay carries the consequence copy",
              "dropeverylocalgrant," in flattened and "agent_revokeevidence" in flattened,
              tui.text()[-700:])
        check("the overlay carries the fleet disclaimer",
              "nonodeinventoryoracknowledgementbarrier" in flattened, tui.text()[-700:])

        # 5. n rejects without revoking: the TS verbatim rejection notice,
        # the overlay closes, and the truth probe shows no revocation.
        tui.type("n")
        tui.pump(0.8)
        check("n rejects with the TS verbatim rejection notice",
              "Rejected. Nothing was applied." in tui.text(), tui.text()[-400:])
        check("the overlay closes after n",
              "LOCAL AGENT REVOKE" not in tui.text(), tui.text()[-400:])
        tui.pump(1.0)
        truth = tui.state()
        check("n leaves the agent unrevoked in the workbench truth",
              not (truth.get("revokedAgents") or []), json.dumps(truth.get("revokedAgents")))

        # 6. re-open and y confirms: the acceptance notice arrives, then
        # the health fail row carries the verdict on the republished
        # snapshot - the revocation visibility IS the success signal.
        tui.slash("/revoke-agent %s" % agent_id)
        check("the overlay reopens for the confirmed path",
              "LOCAL AGENT REVOKE %s?" % agent_id in tui.text(), tui.text()[-600:])
        tui.type("y")
        tui.pump(0.8)
        accepted = wait_for(tui, "revocation accepted", 12)
        check("y confirms and the acceptance notice arrives", accepted, tui.text()[-500:])
        check("the overlay closes after y",
              "LOCAL AGENT REVOKE" not in tui.text(), tui.text()[-300:])

        # The truth probe confirms the genuine mutation path ran.
        deadline = time.monotonic() + 12
        revoked_truth = False
        while time.monotonic() < deadline:
            truth = tui.state()
            if agent_id in (truth.get("revokedAgents") or []):
                revoked_truth = True
                break
            tui.pump(0.5)
        check("the workbench truth reports the revocation", revoked_truth,
              json.dumps(tui.state().get("revokedAgents")))

        # 7. the health panel fail row with the agent identity appears
        # within the settle window.
        tui.slash("/health")
        deadline = time.monotonic() + 15
        fail_row = False
        while time.monotonic() < deadline:
            squashed = re.sub(r"\s+", " ", tui.text())
            if "Agent %s is revoked on this node" % agent_id in squashed or "Agent %s is revoked" % agent_id in squashed:
                fail_row = True
                break
            tui.pump(0.5)
        check("the health fail row names the revoked agent", fail_row, tui.text()[-800:])
        tui.send("\x1b")
        tui.pump(0.5)

        # 8. the double-revoke sequence refuses with the TS verbatim
        # already-revoked sentence (client pre-check or server verdict,
        # same verbatim wording either way).
        tui.slash("/revoke-agent %s" % agent_id)
        check("the double-revoke refuses verbatim",
              "Agent %s is already revoked locally." % agent_id in tui.text(),
              tui.text()[-500:])
        check("no confirmation overlay opens for a revoked agent",
              "LOCAL AGENT REVOKE" not in tui.text(), tui.text()[-300:])

    # 9. clean quit.
    tui.type("q")
    tui.pump(0.8)
    deadlined = time.monotonic() + 6
    exited = False
    while time.monotonic() < deadlined:
        done, status = os.waitpid(tui.pid, os.WNOHANG)
        if done == tui.pid:
            exited = True
            check("q exits with status 0", os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0,
                  "status=%s" % status)
            break
        tui.pump(0.3)
    if not exited:
        check("q exits the client", False, "still running")
finally:
    tui.close()
print()
if failures:
    print("FAILED: %d check(s)" % len(failures), flush=True)
    sys.exit(1)
print("ALL PASS", flush=True)
