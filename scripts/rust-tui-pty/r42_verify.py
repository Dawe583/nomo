"""r42 PTY verification: session-scoped model select in the production Rust
client chain. The picker gains the TS two-entry design: key m is the
default scope, Alt+P the session scope restricted to the session provider,
/models infers by active session. Refusals ride the notice verbatim."""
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r42-case-"))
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
    # A session must exist before session scope means anything.
    tui.type("i")
    tui.pump(0.4)
    # CODEBLOCK prompts get the markdown canned reply ending in
    # "Closing line"; a bare prompt gets the plain default reply.
    # Never "hello fixture" - that one is magic in the fixture harness.
    tui.type("model probe CODEBLOCK")
    tui.pump(0.3)
    tui.send("\r")
    deadline = time.monotonic() + 30
    answered = False
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "Closing line" in tui.text() or "Closing line" in bytes(tui.output).decode("utf-8", "replace"):
            answered = True
            break
    check("the first turn completes so the session settles", answered, tui.dump()[-400:])
    tui.pump(1.0)
    # 1. default scope: key m opens the picker naming new-sessions scope.
    tui.type("m")
    tui.pump(0.6)
    check("key m opens the picker in default scope",
          "model (new sessions)" in tui.text(),
          tui.text()[-400:])
    tui.send("\x1b")  # Esc closes
    tui.pump(0.4)
    check("Esc closes the picker",
          "model (new sessions)" not in tui.text(),
          tui.text()[-300:])
    # 2. Alt+P opens the session scope, named honestly.
    tui.send("\x1bp")  # Alt+P
    tui.pump(0.6)
    check("Alt+P opens the picker in session scope",
          "model (this conversation)" in tui.text(),
          tui.text()[-400:])
    # 3. session scope restricts the catalog to the session provider:
    # the fixture session provider is the only attached one, so rows exist.
    check("session scope lists the provider's models",
          "fixture" in tui.text(),
          tui.text()[-400:])
    # 4. Enter selects: the acceptance notice names the model after the
    # round trip. The fixture catalog carries exactly one model, so the
    # first selectable row is it.
    tui.send("\r")
    tui.pump(1.5)
    check("the acceptance notice names the session model",
          "this conversation now uses model" in tui.text(),
          tui.text()[-500:])
    # 4b. filter honesty: a needle matching nothing shows the TS empty state,
    # never fabricated rows or a provider blame row.
    tui.send("\x1bp")
    tui.pump(0.5)
    tui.type("zzzz-no-such-model")
    tui.pump(0.5)
    check("the filtered picker reports honest emptiness",
          "No models match the current filter." in tui.text(),
          tui.text()[-400:])
    tui.send("\x1b")
    tui.pump(0.4)
    check("Esc clears the picker filter before closing",
          "model (this conversation)" in tui.text() and "zzzz-no-such-model" not in tui.text(),
          tui.text()[-400:])
    tui.send("\x1b")
    tui.pump(0.4)
    check("the second Esc closes the filtered picker",
          "model (this conversation)" not in tui.text(),
          tui.text()[-300:])
    # 5. /models is TS-exact: it opens the picker in DEFAULT scope even
    # inside an active session - session scope is Alt+P only, no slash
    # inference exists anywhere in the TypeScript surface.
    tui.pump(0.4)
    tui.type("i")
    tui.pump(0.3)
    tui.type("/models")
    tui.pump(0.2)
    tui.send("\r")
    tui.pump(0.6)
    check("/models opens the picker in default scope exactly like TS",
          "model (new sessions)" in tui.text(),
          tui.text()[-400:])
    tui.send("\x1b")
    tui.pump(0.4)
    # 6. clean quit.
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
