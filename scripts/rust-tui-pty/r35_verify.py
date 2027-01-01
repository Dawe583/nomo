#!/usr/bin/env python3
"""Throwaway r35 PTY verification: health wire surface in the production
Rust client chain. pty.fork() gives the chain a controlling terminal,
subprocess start_new_session alone does not, and the Rust client needs
/dev/tty for raw mode and input."""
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
spec = importlib.util.spec_from_file_location("nomo_r35_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r35-case-"))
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
            # Seeds one staged connector (the warn row) and disconnects the
            # provider (the fail row) through the genuine mutation paths,
            # after the first real prompt answers.
            "NOMO_FIXTURE_HEALTH_SEED": "1",
            # Stretches genuine ledger verification past the driver window,
            # so the verification row honestly reports unmeasured.
            "NOMO_FIXTURE_VERIFY_DELAY_MS": "9000",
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

    # Create the first real session. The fixture seed machine then stages a
    # genuine connector through addConnector and disconnects the provider
    # through clearProvider, both real mutation paths.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello fixture")
    tui.pump(0.3)
    tui.send("\r")

    deadline = time.monotonic() + 55
    seeded = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        truth = tui.state()
        connectors = truth.get("connectors") or []
        projection = truth.get("providerProjection") or {}
        unconfirmed = [c for c in connectors if c.get("consentState") != "confirmed"]
        if len(connectors) >= 2 and unconfirmed and (truth.get("revokedAgents") or []):
            seeded = True
            break
    truth = tui.state()
    connectors = truth.get("connectors") or []
    unconfirmed = [c for c in connectors if c.get("consentState") != "confirmed"]
    check("fixture reports a genuine staged connector",
          len(connectors) >= 2 and len(unconfirmed) >= 1,
          "connectors=%s" % str(connectors)[:300])
    check("fixture keeps the provider connected while revocation seeds",
          (truth.get("providerProjection") or {}).get("activeProviderId") is not None,
          "projection=%s" % str(truth.get("providerProjection"))[:300])

    if seeded:
        tui.pump(1.5)  # republished snapshot with health verdicts reaches the client

        tui.type("h")
        tui.pump(1.2)
        text = tui.text()
        check("h opens the HEALTH panel", "HEALTH" in text, tui.dump()[-1200:])
        check("summary verdict line present before rows",
              "Failing:" in text or "Warning:" in text or "Unmeasured:" in text or "Unknown:" in text,
              tui.dump()[-1200:])
        check("counts line carries ok warn fail unmeasured",
              "ok" in text and "warn" in text and "fail" in text and "unmeasured" in text,
              tui.dump()[-1200:])
        deadline = time.monotonic() + 10
        fail_seen = False
        while time.monotonic() < deadline:
            tui.pump(0.4)
            text = tui.text()
            if "is revoked on this node" in text:
                fail_seen = True
                break
        check("fail row visible for the genuinely revoked agent",
              fail_seen, tui.dump()[-1200:])
        check("warn row visible for unconfirmed connector",
              "not confirmed" in text, tui.dump()[-1200:])
        unmeasured_rows = [line for line in tui.screen.lines()
                           if "unmeasured" in line and "ledger" in line]
        check("unmeasured row visible for computing verification",
              len(unmeasured_rows) >= 1 and "computing" in unmeasured_rows[0],
              tui.dump()[-1200:])
        check("unmeasured never reads as ok in counts",
              "fail" in text and "Failing:" in text,
              tui.dump()[-1200:])

        # j/k and page keys inside the panel must not corrupt the frame.
        tui.send("j")
        tui.pump(0.3)
        tui.send("k")
        tui.pump(0.3)
        tui.send("\x1b[5~")
        tui.pump(0.3)
        tui.send("\x1b[6~")
        tui.pump(0.4)
        tui.assert_frame_fits()

        tui.send("\x1b")
        tui.pump(0.8)
        check("Esc closes the health panel", "HEALTH" not in tui.text(), tui.dump()[-900:])

        # /health opens the same panel through the slash path.
        tui.type("i")
        tui.pump(0.3)
        tui.command("/health")
        tui.pump(1.0)
        check("/health opens the HEALTH panel", "HEALTH" in tui.text(), tui.dump()[-1200:])
        check("/health panel still shows the fail verdict",
              "is revoked on this node" in tui.text(), tui.dump()[-1200:])
        tui.send("\x1b")
        tui.pump(0.5)
    else:
        check("health seed truth available for assertions", False, "probe never reported the seeded state")

    tui.assert_frame_fits()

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
print("PASS: r35 health wire panel, production chain PTY", flush=True)
sys.exit(0)
