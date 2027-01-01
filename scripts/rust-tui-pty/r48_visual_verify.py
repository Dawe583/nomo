#!/usr/bin/env python3
"""Visual refinement verification: width-tiered hints, theme reach, slash
completion menu and non-interactive caps.

The contract asserted here:
- the header hint row is width-tiered: 40 columns keeps `? help`,
  `Ctrl+P cmds`, `i prompt` and `q quit`; wider terminals earn `m models`,
  `A approvals`, `/ search`, then `o sessions`/`Ctrl+O activity`, then the
  scroll keys;
- `/theme solarized-dark` actually repaints the chrome: the raw ANSI stream
  carries the solarized accent, not just the default palette;
- typing `/` in the composer opens a filtered command menu, Enter runs the
  selected command and Tab completes it;
- a dumb terminal or CI is refused with exit 2 before any alternate screen,
  raw mode, mouse capture or color sequence is written, mirroring the TS
  caps gate.
"""
import fcntl
import importlib.util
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
spec = importlib.util.spec_from_file_location("nomo_r48_base", BASE)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

Screen = module.Screen
ROOT = module.ROOT
BINARY = module.require_rust_binary()

failures = []


def check(label, condition, detail=""):
    if condition:
        print("PASS: %s" % label, flush=True)
    else:
        failures.append(label)
        print("FAIL: %s %s" % (label, detail), flush=True)


class Tui:
    """One production-chain client in a PTY at a fixed size."""

    def __init__(self, columns, rows, color=True, *, view=None):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r48-case-"))
        self.state_path = self.directory / "state.json"
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": str(self.directory),
            "TERM": "xterm-256color",
            "NOMO_TUI_MOTION": "0",
            "NOMO_TUI_TYPE_TO_COMPOSE": "0",
            "NOMO_DATA_DIR": str(self.directory / "data"),
            "NOMO_FIXTURE_STATE": str(self.state_path),
            "NVIDIA_API_KEY": "local-fixture-credential",
        }
        if not color:
            env["NO_COLOR"] = "1"
        env["NOMO_TUI_RS_BIN"] = BINARY
        argv = [
            "node",
            "--import",
            str(module.FIXTURE_PATH),
            "packages/cli/bin/nomo.mjs",
            "tui",
            *(["--view", view] if view is not None else ["--frontend", "rust"]),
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

    def boot(self, seconds=25):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.pump(0.2)
            if "waiting for snapshot" not in self.screen.text() and self.screen.text().strip():
                return True
        return False

    def settle_splash(self, seconds=6):
        """The boot splash card owns the frame for its first 900 ms exactly
        like the TypeScript startup splash, so a frame read right after boot
        can miss the brand and the hint row entirely. Pump until real chrome
        appears; the deadline only bounds a genuinely broken frame."""
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.pump(0.3)
            if "? help" in self.screen.text():
                return True
        return False

    def text(self):
        return self.screen.text()

    def lines(self):
        return self.screen.lines()

    def send(self, data):
        os.write(self.master, data if isinstance(data, bytes) else data.encode())

    def type(self, text):
        for character in text:
            self.send(character)
            self.pump(0.05)

    def slash(self, command, seconds=8):
        self.type("i")
        self.pump(0.3)
        self.type(command)
        self.pump(0.2)
        self.send("\r")
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.pump(0.2)
            if command in self.text():
                return
            if "THEME" in self.text() or "color" in self.text():
                return

    def quit(self):
        self.send("q")
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            self.pump(0.2)
            done, status = os.waitpid(self.pid, os.WNOHANG)
            if done:
                return status
        return None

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


def header_hints(columns, rows):
    """Boot one client at this size and return its header hint row."""
    tui = Tui(columns, rows, color=False)
    try:
        booted = tui.boot()
        check("client booted at %dx%d" % (columns, rows), booted)
        if not booted:
            return ""
        # Let the first frame settle past the boot splash card.
        tui.settle_splash()
        lines = tui.lines()
        check(
            "frame keeps %d rows at %dx%d" % (rows, columns, rows),
            len(lines) == rows,
            "lines=%d" % len(lines),
        )
        for line in lines:
            if "? help" in line:
                return line
        return ""
    finally:
        tui.quit()
        tui.close()


# Exercise the default launcher without typing any shortcut to open the view.
tui = Tui(100, 30, color=False, view="approvals")
try:
    check(
        "--view approvals opens the Rust panel on startup",
        tui.boot() and tui.settle_splash() and "no pending approvals" in tui.text(),
        tui.text(),
    )
    tui.send("\x1b")
    tui.pump(0.5)
    check(
        "Esc dismisses the initial panel and returns to chat",
        "no pending approvals" not in tui.text() and "? help" in tui.text(),
        tui.text(),
    )
finally:
    tui.quit()
    tui.close()


# ---------------------------------------------------------------------------
# 1. Width-tiered hints, four real terminals
# ---------------------------------------------------------------------------
narrow = header_hints(40, 14)
for needle in ["? help", "Ctrl+P cmds", "i prompt", "q quit"]:
    check("40 columns shows %r" % needle, needle in narrow, narrow)
check("40 columns keeps the model picker out", "m models" not in narrow, narrow)

medium = header_hints(80, 24)
for needle in ["m models", "A approvals", "/ search"]:
    check("80 columns shows %r" % needle, needle in medium, medium)
check("80 columns keeps the panel switcher out", "o sessions" not in medium, medium)

wide = header_hints(120, 40)
for needle in ["o sessions", "Ctrl+O activity"]:
    check("120 columns shows %r" % needle, needle in wide, wide)

widest = header_hints(200, 48)
for needle in ["Up/Down scroll", "g/G ends"]:
    check("200 columns shows %r" % needle, needle in widest, widest)


def invisible_menu_case(columns, rows):
    """Below 12 rows the menu is not painted and must not consume keys."""
    tui = Tui(columns, rows, color=False)
    try:
        check(
            "client booted at %dx%d for the invisible-menu case" % (columns, rows),
            tui.boot(),
        )
        tui.pump(0.5)
        tui.type("i")
        tui.pump(0.3)
        tui.type("/th")
        tui.pump(0.5)
        check(
            "%dx%d paints no menu below 12 rows" % (columns, rows),
            "Theme (color" not in tui.text(),
            tui.text()[-400:],
        )
        # The first Esc must close the composer, not an invisible menu.
        tui.send("\x1b")
        tui.pump(0.4)
        check(
            "%dx%d first Esc closes the composer" % (columns, rows),
            "/th" not in tui.text(),
            tui.text()[-300:],
        )
        # Enter submits the literal draft; the hidden /theme never runs.
        tui.type("i")
        tui.pump(0.3)
        tui.type("/th")
        tui.pump(0.3)
        tui.send("\r")
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            tui.pump(0.2)
            if "/th is not available" in tui.text():
                break
        check(
            "%dx%d Enter submits the literal draft, not /theme" % (columns, rows),
            "THEME: color" not in tui.text()
            and "/th is not available" in tui.text(),
            tui.text()[-400:],
        )
    finally:
        tui.quit()
        tui.close()


for columns, rows in [(80, 10), (40, 11)]:
    invisible_menu_case(columns, rows)

# 12 rows is the smallest visible menu: it must keep one body row.
tui = Tui(80, 12, color=False)
try:
    check("client booted at 80x12 for the menu geometry case", tui.boot())
    tui.pump(0.5)
    tui.type("i")
    tui.pump(0.3)
    tui.type("/th")
    tui.pump(0.5)
    lines = tui.lines()
    check(
        "80x12 shows the slash menu",
        "Theme (color" in tui.text(),
        tui.text()[-400:],
    )
    check(
        "80x12 keeps a transcript body row above the menu",
        "/theme" not in lines[5] and "Theme (color" not in lines[5],
        repr(lines[5]),
    )
    check(
        "80x12 paints the menu directly above the separator",
        "Theme (color" in lines[7] and "/health" in lines[8],
        repr(lines[7:9]),
    )
finally:
    tui.quit()
    tui.close()

# ---------------------------------------------------------------------------
# 2. Theme reach and 3. Slash completion menu on one color-enabled client
# ---------------------------------------------------------------------------
tui = Tui(80, 24, color=True)
try:
    booted = tui.boot()
    check("color client booted", booted)
    tui.settle_splash()
    tui.pump(0.3)
    raw = bytes(tui.output)
    # Default palette accent (0xcf,0x6b,0x3e) is painted on the brand and
    # the hint keys; without theme reach this sequence would be absent.
    check(
        "default theme accent reaches the frame",
        b"38;2;207;107;62" in raw,
        "no default accent SGR in %d bytes" % len(raw),
    )

    # Slash menu: typing a bare command draft opens the filtered menu.
    tui.type("i")
    tui.pump(0.4)
    tui.type("/th")
    tui.pump(0.5)
    frame = tui.text()
    check(
        "typing /th opens the slash menu with /theme",
        "/theme" in frame and "Theme (color" in frame,
        frame[-600:],
    )

    # Enter runs the selected suggestion through the normal slash dispatch.
    tui.send("\r")
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "THEME: color" in tui.text():
            break
    check(
        "Enter runs the selected suggestion",
        "THEME: color" in tui.text(),
        tui.text()[-500:],
    )
    tui.send("\x1b")
    tui.pump(0.5)

    # Tab completes the selection; Down moves it first.
    tui.type("i")
    tui.pump(0.4)
    tui.type("/mo")
    tui.pump(0.5)
    check(
        "/mo opens a multi-row menu",
        "/models" in tui.text() and "/model" in tui.text(),
        tui.text()[-500:],
    )
    tui.send("\x1b[B")  # Down
    tui.pump(0.4)
    tui.send("\t")
    tui.pump(0.5)
    check(
        "Down then Tab completes to /model",
        any(
            line.lstrip().startswith("\u2502") and "/model" in line and "/models" not in line
            for line in tui.lines()
        ),
        tui.text()[-400:],
    )
    tui.send("\x1b")
    tui.pump(0.4)

    # Esc dismisses the menu without closing the composer; a second Esc
    # closes the composer.
    tui.type("i")
    tui.pump(0.3)
    tui.type("/th")
    tui.pump(0.5)
    tui.send("\x1b")
    tui.pump(0.4)
    check(
        "Esc dismisses the menu but keeps the draft",
        any(
            line.lstrip().startswith("\u2502") and "/th" in line for line in tui.lines()
        )
        and "Theme (color" not in tui.text(),
        tui.text()[-400:],
    )
    tui.send("\x1b")
    tui.pump(0.4)
    check(
        "a second Esc closes the composer",
        not any(line.lstrip().startswith("\u2502") and "/th" in line for line in tui.lines()),
        tui.text()[-300:],
    )

    # A cursor move is not a draft edit: it must not reopen a dismissed
    # menu. Typing is an edit: it reopens the menu.
    tui.type("i")
    tui.pump(0.3)
    tui.type("/th")
    tui.pump(0.5)
    tui.send("\x1b")  # dismiss
    tui.pump(0.4)
    tui.send("\x1b[D")  # Left: cursor move, no draft change
    tui.pump(0.4)
    check(
        "a cursor move keeps the dismissed menu closed",
        "Theme (color" not in tui.text(),
        tui.text()[-400:],
    )
    tui.send("\x1b[C")  # Right: back to the end, still no draft change
    tui.pump(0.4)
    tui.type("e")
    tui.pump(0.5)
    check(
        "typing after a dismissal reopens the menu",
        "Theme (color" in tui.text(),
        tui.text()[-400:],
    )
    tui.send("\x1b")
    tui.pump(0.3)
    tui.send("\x1b")
    tui.pump(0.4)

    # Typing shrinks the list: the selection must reset to the first
    # candidate so the marker is never absent or stale.
    tui.type("i")
    tui.pump(0.3)
    tui.type("/mo")
    tui.pump(0.5)
    tui.send("\x1b[B")  # Down: select the second candidate
    tui.pump(0.4)
    tui.type("d")
    tui.pump(0.5)
    selected = [line for line in tui.lines() if "\u25b8" in line]
    check(
        "typing resets the menu selection to the first candidate",
        any("/models" in line for line in selected),
        "\n".join(selected) or tui.text()[-400:],
    )
    tui.send("\x1b")
    tui.pump(0.3)
    tui.send("\x1b")
    tui.pump(0.4)

    # /theme solarized-dark repaints the chrome with the new accent.
    tui.slash("/theme solarized-dark")
    tui.pump(1.0)
    raw = bytes(tui.output)
    check(
        "solarized-dark accent reaches the frame",
        b"38;2;214;113;71" in raw,
        "no solarized accent SGR after /theme",
    )
    check(
        "/theme solarized-dark reports the switch",
        "color solarized-dark for this session" in tui.text(),
        tui.text()[-400:],
    )
    status = tui.quit()
    check(
        "color client exits 0",
        status is not None and os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0,
        "status=%s" % status,
    )
finally:
    tui.close()


# ---------------------------------------------------------------------------
# 4. Non-interactive caps: dumb terminal and CI are refused before setup
# ---------------------------------------------------------------------------
def run_direct(env_extra):
    directory = Path(tempfile.mkdtemp(prefix="nomo-r48-caps-"))
    env = {
        "PATH": os.environ.get("PATH", ""),
        "HOME": str(directory),
        "NOMO_DATA_DIR": str(directory),
        "TERM": "xterm-256color",
        "NOMO_TUI_MOTION": "0",
        "NOMO_TUI_TYPE_TO_COMPOSE": "0",
    }
    env.update(env_extra)
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(str(ROOT))
        os.execvpe(BINARY, [BINARY], env)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    output = bytearray()
    deadline = time.monotonic() + 8
    status = None
    while time.monotonic() < deadline:
        if select.select([fd], [], [], 0.05)[0]:
            try:
                chunk = os.read(fd, 65536)
            except OSError:
                chunk = b""
            if not chunk:
                break
            output.extend(chunk)
        done, raw_status = os.waitpid(pid, os.WNOHANG)
        if done:
            status = raw_status
            break
    # The child may close the PTY a moment before it is reaped; wait for
    # the exit status rather than racing WNOHANG once.
    if status is None:
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            done, raw_status = os.waitpid(pid, os.WNOHANG)
            if done:
                status = raw_status
                break
            time.sleep(0.05)
    try:
        os.close(fd)
    except OSError:
        pass
    shutil.rmtree(directory, ignore_errors=True)
    return status, bytes(output)


for label, extra in [
    ("TERM=dumb", {"TERM": "dumb"}),
    ("CI=1", {"CI": "1"}),
]:
    status, output = run_direct(extra)
    check(
        "%s exits 2" % label,
        status is not None and os.WIFEXITED(status) and os.WEXITSTATUS(status) == 2,
        "status=%s output=%r" % (status, output[-200:]),
    )
    check(
        "%s names the interactive TTY requirement" % label,
        b"requires an interactive TTY" in output,
        output[-300:],
    )
    check(
        "%s never enters the alternate screen" % label,
        b"\x1b[?1049h" not in output,
        output[-300:],
    )
    check(
        "%s never captures the mouse" % label,
        b"\x1b[?1000h" not in output and b"\x1b[?1006h" not in output,
        output[-300:],
    )
    check(
        "%s never enables bracketed paste" % label,
        b"\x1b[?2004h" not in output,
        output[-300:],
    )
    check(
        "%s never paints color" % label,
        b"\x1b[38;2;" not in output,
        output[-300:],
    )

print()
if failures:
    print("FAILED: %d check(s)" % len(failures), flush=True)
    sys.exit(1)
print("ALL PASS", flush=True)
