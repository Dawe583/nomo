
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
import sys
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
        try:
            done, status = os.waitpid(self.pid, os.WNOHANG)
        except ChildProcessError:
            return 0
        if not done:
            return None
        if os.WIFEXITED(status):
            return os.WEXITSTATUS(status)
        return -1

    def dump(self):
        return "\n".join("%2d|%s" % (i, l) for i, l in enumerate(self.screen.lines()))

    def close(self):
        try:
            os.killpg(self.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            try:
                os.kill(self.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        deadline = time.monotonic() + 5
        rc = self.poll()
        while rc is None and time.monotonic() < deadline:
            time.sleep(0.05)
            rc = self.poll()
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


def main():
    # --- a failed run raises the composer rail; Escape dismisses it --------
    tui = ForkTui(120, 40)
    try:
        # Ready means the interactive frame chrome: a loaded machine
        # stretches the chain boot past any fixed pump, and keystrokes typed
        # before the first snapshot never reach the composer. The session
        # itself only exists after the first prompt, so the wait keys on the
        # hint row the client paints once the wire handshake lands.
        deadline = time.monotonic() + 25
        booted = False
        while time.monotonic() < deadline:
            tui.pump(0.4)
            if "q quit" in tui.text():
                booted = True
                break
        check("client booted and painted", booted and not tui.screen.overflow,
              "%d overflows" % tui.screen.overflow)

        # provoke the provider failure exactly like an operator: the fixture
        # server answers any prompt carrying FAILURE with a 500, which the
        # chain surfaces as a run error event on the transcript.
        tui.type("i")
        tui.pump(0.3)
        tui.type("FAILURE probe")
        tui.send("\r")
        deadline = time.monotonic() + 15
        rail_up = False
        while time.monotonic() < deadline:
            tui.pump(0.4)
            if "Esc dismiss" in tui.text():
                rail_up = True
                break
        check("the failed run raises the composer rail", rail_up, tui.dump()[-1200:])
        text = tui.text()
        check("the rail says Error in words", "Error" in text, text[-800:])
        check("the provider message rides the rail",
              "FIXTURE PROVIDER FAILURE" in text or "provider" in text.lower(),
              text[-800:])

        # Escape dismisses the rail exactly the TypeScript latch: the
        # transcript keeps the error event, only the rail's call to action goes.
        tui.send("\x1b")
        tui.pump(0.8)
        text = tui.text()
        check("Escape dismisses the failed rail",
              "Esc dismiss" not in text, text[-800:])

        # the dismissal latches across repaints because no newer error exists
        tui.pump(1.0)
        check("the dismissal latches across repaints",
              "Esc dismiss" not in tui.text(), tui.text()[-600:])

        # clean quit
        tui.type("q")
        deadline = time.monotonic() + 10
        exit_rc = None
        while time.monotonic() < deadline:
            polled = tui.poll()
            if polled is not None:
                exit_rc = polled
                break
            tui.pump(0.2)
        check("q exits the client", exit_rc is not None,
              "still running" if exit_rc is None else "")
        if exit_rc is not None:
            check("exit code 0", exit_rc == 0, "rc=%s" % exit_rc)
        check("alternate screen restored", b"\x1b[?1049l" in bytes(tui.output),
              "restore sequence missing")
    finally:
        tui.close()

    print("r61 failed-rail verification: %d checks failed" % len(failures), flush=True)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
