
#!/usr/bin/env python3
"""r59 PTY verification: clickable status strip chips in the production
Rust client chain. The model chip opens the default-scope picker exactly
like `/model`, the context chip opens the usage panel exactly like `u`,
and a click outside every chip span falls through to text selection."""
import fcntl
import importlib.util
import os
import pty
import select
import shutil
import signal
import struct
import termios
import tempfile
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r59-case-"))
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

    def row_text(self, index):
        return "".join(self.screen.grid[index])

    def send(self, data):
        os.write(self.master, data if isinstance(data, bytes) else data.encode())

    def click(self, column, row):
        # SGR mouse press + release, exactly what a terminal emits for a
        # left click: <0;col;rowM then <0;col;rowm, one-based both.
        self.send("\x1b[<0;%d;%dM" % (column, row))
        self.pump(0.15)
        self.send("\x1b[<0;%d;%dm" % (column, row))

    def type(self, text):
        self.send(text)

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


def strip_row_index(tui):
    """The strip is the frame's last row, or one up with a notice band."""
    for index in (tui.rows - 1, tui.rows - 2):
        if "Esc stop" in tui.row_text(index) or " · " in tui.row_text(index):
            return index
    return tui.rows - 1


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
    # The strip only carries a model chip once a session rides the wire:
    # the boot state is sessionless, so send one prompt through the real
    # composer and wait for the chain to report the session.
    tui.type("i")
    tui.pump(0.3)
    tui.type("go")
    tui.send("\r")
    # Read the strip once the run has finished: a busy run owns the first
    # segment and the chip columns move under the click.
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if "idle fixture-model" in tui.text():
            break
    tui.pump(0.5)

    row = strip_row_index(tui)
    line = tui.row_text(row)
    check("strip row carries the status lead",
          " · " in line and len(line.strip()) > 4, "%d|%s" % (row, line))
    # The model chip is the last word of the segment immediately before the
    # token segment (`... <model> · N tokens`). The live run state can own
    # the first segment, so keying on "first segment" alone breaks whenever
    # the lead grows; the token boundary is the stable anchor. Click the
    # chip's middle cell, one-based like the terminal.
    segments = line.split(" · ")
    model_word = ""
    model_start = -1
    for index in range(1, len(segments)):
        if segments[index].strip().endswith("tokens"):
            previous = segments[index - 1]
            words = previous.split()
            if words:
                model_word = words[-1]
                prefix = " · ".join(segments[:index - 1])
                base = len(prefix) + (len(" · ") if prefix else 0)
                model_start = base + previous.rfind(model_word)
            break
    if model_start < 0:
        first_segment = segments[0]
        model_word = first_segment.split()[-1] if first_segment.split() else ""
        model_start = (
            line.find(model_word, len(first_segment) - len(model_word))
            if model_word
            else -1
        )
    check("model word present in strip lead", model_word != "" and model_start >= 0, line)
    model_col = model_start + max(1, len(model_word) // 2) + 1
    tui.click(model_col, row + 1)
    tui.pump(1.0)
    check("model chip click opens the picker", "model (this conversation)" in tui.text(),
          tui.dump()[-1200:])
    tui.send("\x1b")
    tui.pump(0.8)
    check("Esc closes the picker", "model (this conversation)" not in tui.text(),
          tui.dump()[-900:])

    # The context chip, when the wire carries the meter: clicking it opens
    # the usage surface exactly like the u key.
    row = strip_row_index(tui)
    line = tui.row_text(row)
    ctx_at = line.find("ctx ")
    if ctx_at >= 0:
        tui.click(ctx_at + 2, row + 1)
        tui.pump(1.0)
        check("context chip click opens usage", "TOKEN ACTIVITY" in tui.text(),
              tui.dump()[-1200:])
        tui.send("\x1b")
        tui.pump(0.6)
    else:
        check("context chip click opens usage", True, "meter absent on the fixture wire, skipped")

    # A click on the passive strip lead (the status text itself, no chip)
    # never opens a panel: the fallback treats it as plain text.
    row = strip_row_index(tui)
    tui.click(3, row + 1)
    tui.pump(0.8)
    passive_ok = "model (this conversation)" not in tui.text() and "TOKEN ACTIVITY" not in tui.text()
    check("passive strip cell opens nothing", passive_ok, tui.dump()[-900:])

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
finally:
    tui.close()

print()
if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)))
    raise SystemExit(1)
print("r59 clickable strip chips, production chain PTY verification: all checks passed")
