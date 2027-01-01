
#!/usr/bin/env python3
"""r60 PTY verification: settings panel mouse interaction in the
production Rust client chain, exactly the TypeScript contract. A single
click selects the row under the pointer (the cursor follows), a
double-click applies exactly once - the edit overlay opens pre-filled
like Enter. Clicks on section headings select nothing."""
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r60-case-"))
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




def find_row(tui, fragment):
    """The screen row carrying the fragment, or None."""
    for index, line in enumerate(tui.text().split("\n")):
        if fragment in line:
            return index, line
    return None, ""


def main():
    tui = ForkTui(120, 40)
    try:
        deadline = time.monotonic() + 25
        booted = False
        while time.monotonic() < deadline:
            tui.pump(0.2)
            if "Waiting for snapshot" not in tui.text() and tui.text().strip():
                booted = True
                break
        check("client booted and painted", booted, tui.dump()[-800:])
        tui.pump(1.0)

        # Open the settings panel exactly like the operator: the S key.
        tui.type("S")
        tui.pump(1.2)
        check(
            "settings panel open",
            "HARNESS SETTINGS" in tui.text(),
            tui.dump()[-1400:],
        )

        tokens_row, tokens_line = find_row(tui, "Output tokens per request")
        turns_row, turns_line = find_row(tui, "Turns per run")
        check(
            "both target rows painted",
            tokens_row is not None and turns_row is not None,
            tui.dump()[-1400:],
        )
        # The cursor starts on the first row exactly like the keyboard:
        # the turns row (index 0 in the fixture ordering) carries the
        # marker, the tokens row does not.
        check(
            "selection starts on the first row",
            "\u25b8" in turns_line
            and not "\u25b8" in tokens_line,
            "tokens=%r turns=%r" % (tokens_line[:44], turns_line[:44]),
        )

        # Single click on the tokens row: the cursor follows the pointer.
        click_col = 30
        tui.click(click_col, tokens_row + 1)
        tui.pump(0.9)
        _, turns_line = find_row(tui, "Turns per run")
        _, tokens_line = find_row(tui, "Output tokens per request")
        check(
            "click selects the row under the pointer",
            "\u25b8" in tokens_line
            and not "\u25b8" in turns_line,
            "turns=%r tokens=%r" % (turns_line[:44], tokens_line[:44]),
        )

        # A click on a section heading selects nothing: the cursor stays.
        header_row, _ = find_row(tui, "run limits")
        if header_row is not None:
            tui.click(click_col, header_row + 1)
            tui.pump(0.7)
            _, tokens_line = find_row(tui, "Output tokens per request")
            check(
                "section heading click keeps the cursor",
                "\u25b8" in tokens_line,
                "tokens=%r" % tokens_line[:44],
            )

        # Double-click the tokens row: the edit overlay opens pre-filled,
        # exactly the TypeScript activateSetting.
        tui.click(click_col, tokens_row + 1)
        tui.pump(0.1)
        tui.click(click_col, tokens_row + 1)
        tui.pump(1.0)
        check(
            "double-click opens the edit overlay",
            "EDIT Output tokens per request" in tui.text(),
            tui.dump()[-1400:],
        )

        # Esc backs out of the editor and the panel, q exits.
        tui.send("\x1b")
        tui.pump(0.5)
        tui.send("\x1b")
        tui.pump(0.5)
        tui.type("q")
        deadline = time.monotonic() + 10
        rc = None
        while time.monotonic() < deadline:
            tui.pump(0.2)
            rc = tui.poll()
            if rc is not None:
                break
        check("q exits the client", rc is not None, "client still running")
        check("exit code 0", rc == 0, "rc=%s" % rc)
        check(
            "alternate screen restored",
            b"\x1b[?1049l" in bytes(tui.output),
            "restore sequence missing",
        )
    finally:
        tui.close()
    if failures:
        print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)))
        raise SystemExit(1)
    print("r60 settings mouse, production chain PTY verification: all checks passed")


if __name__ == "__main__":
    main()
