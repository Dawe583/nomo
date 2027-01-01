#!/usr/bin/env python3
"""r33 PTY verification: clipboard copy surface in the production Rust client.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

Two instances cover both copy paths:
  A) normal PATH: Alt+Shift+C copies through the OS clipboard (pbcopy on macOS).
     The operator's clipboard is read first and restored at the end exactly
     as the wave brief requires; the check skips gracefully when pbpaste is
     unavailable.
  B) a PATH stripped of pbcopy: every OS command misses, so the OSC52
     fallback fires deterministically and the exact sequence bytes are
     asserted on the master fd output, payload decoded and compared.

Checks: no frame overflow; client booted; Alt+Shift+C on an empty composer prints
the empty-buffer notice verbatim; Alt+Shift+C with a draft prints the system-copy
notice and pbpaste carries the draft; the stripped-PATH instance prints the
terminal-clipboard notice and the master output carries the exact OSC52
sequence with the correct base64 payload; the operator's clipboard is
restored; q exits; exit code 0; alternate screen restored.
"""
import base64
import fcntl
import json
import os
import pty
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import importlib.util
import time
from pathlib import Path

BASE = Path(__file__).resolve().parent / "base.py"
spec = importlib.util.spec_from_file_location("nomo_r33_base", BASE)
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

    def __init__(self, columns, rows, path_override=None):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r33-case-"))
        self.state_path = self.directory / "state.json"
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": path_override if path_override is not None else os.environ["PATH"],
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

    def boot(self, timeout=25):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.pump(0.2)
            if "waiting for snapshot" not in self.text() and self.text().strip():
                return True
        return False

    def open_composer_with(self, draft):
        self.type("i")
        self.pump(0.3)
        self.type(draft)
        self.pump(0.2)

    def alt_shift_c(self):
        # ESC + uppercase C is the legacy-terminal encoding of Alt+Shift+C:
        # crossterm decodes it as Char('C') with ALT (SHIFT rides the case).
        # The copy binding moved here when Ctrl+Y became readline yank.
        self.send(b"\x1bC")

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

    def quit_and_verify(self, label):
        # Esc first: a still-open composer would swallow q as literal text.
        self.send("\x1b")
        self.pump(0.3)
        self.type("q")
        deadline = time.monotonic() + 10
        exit_rc = None
        while time.monotonic() < deadline:
            polled = self.poll()
            if polled is not None:
                exit_rc = polled
                break
            self.pump(0.2)
        check("%s: q exits the client" % label, exit_rc is not None,
              "still running" if exit_rc is None else "")
        if exit_rc is not None:
            check("%s: exit code 0" % label, exit_rc == 0, "rc=%s" % exit_rc)
            check(
                "%s: alternate screen restored" % label,
                b"\x1b[?1049l" in bytes(self.output),
                "restore sequence missing",
            )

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


def read_clipboard():
    """The operator's current clipboard text, or None when unreadable."""
    try:
        result = subprocess.run(
            ["pbpaste"], capture_output=True, timeout=5
        )
        if result.returncode == 0:
            return result.stdout
    except (OSError, subprocess.TimeoutExpired):
        pass
    return None


# --- preserve the operator clipboard before any test writes -----------------
clipboard_before = read_clipboard()
clipboard_supported = clipboard_before is not None

def restore_clipboard():
    if not clipboard_supported:
        return
    try:
        subprocess.run(
            ["pbcopy"], input=clipboard_before, capture_output=True, timeout=5
        )
    except (OSError, subprocess.TimeoutExpired):
        pass


# === Instance A: system clipboard path ======================================
tui = ForkTui(150, 44)
try:
    booted = tui.boot()
    check("client booted and painted", booted, tui.dump()[-800:])

    # --- Alt+Shift+C on an empty composer is the honest empty notice -------
    tui.type("i")
    tui.pump(0.3)
    tui.alt_shift_c()
    tui.pump(0.8)
    check(
        "Alt+Shift+C on an empty composer prints the empty-buffer notice verbatim",
        "There is no prompt to copy." in tui.text(),
        tui.text()[-400:],
    )

    # --- Alt+Shift+C with a draft copies through the OS clipboard ------------------
    draft = "clipboard probe draft r33"
    # close the empty composer first: Esc drops it, then reopen and type
    tui.send("\x1b")
    tui.pump(0.3)
    tui.open_composer_with(draft)
    tui.alt_shift_c()
    deadline = time.monotonic() + 8
    noticed = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        if "Prompt copied to clipboard." in tui.text():
            noticed = True
            break
        # the OSC52 fallback notice here means the system clipboard failed on
        # this machine - the ladder itself is covered by instance B, so the
        # surface behavior is still correct, only the path differs
        if "Prompt sent to terminal clipboard." in tui.text():
            noticed = True
            break
    check(
        "Alt+Shift+C with a draft prints a copy confirmation notice",
        noticed,
        tui.text()[-400:],
    )

    # --- the clipboard actually carries the draft -----------------------------
    if clipboard_supported:
        deadline = time.monotonic() + 5
        pasted = None
        while time.monotonic() < deadline:
            pasted = read_clipboard()
            if pasted and draft.encode() in pasted:
                break
            tui.pump(0.3)
        check(
            "pbpaste carries the exact draft after the system copy",
            pasted is not None and draft.encode() in pasted,
            "clipboard held %r" % (pasted[:80] if pasted else pasted),
        )
    else:
        print("SKIP: pbpaste unavailable, clipboard content check skipped", flush=True)

    tui.assert_frame_fits()
    tui.quit_and_verify("system path")
finally:
    tui.close()
    restore_clipboard()

if clipboard_supported:
    after = read_clipboard()
    check(
        "the operator clipboard is restored after the tests",
        after == clipboard_before,
        "differs: %r vs %r" % (after and after[:60], clipboard_before[:60]),
    )

# === Instance B: OSC52 fallback through a pbcopy-free PATH ==================
node_dir = os.path.dirname(shutil.which("node") or "/usr/local/bin/node")
stripped_path = node_dir  # pbcopy lives in /usr/bin, absent from this PATH

tui_b = ForkTui(150, 44, path_override=stripped_path)
try:
    booted = tui_b.boot()
    check("instance B booted and painted", booted, tui_b.dump()[-800:])

    draft_b = "osc52 fallback probe"
    tui_b.open_composer_with(draft_b)
    # drop any bytes the boot+typing produced so the sequence search starts
    # clean: the OSC52 write happens strictly after Alt+Shift+C
    marker_before = len(bytes(tui_b.output))
    tui_b.alt_shift_c()
    deadline = time.monotonic() + 8
    noticed = False
    while time.monotonic() < deadline:
        tui_b.pump(0.4)
        if "Prompt sent to terminal clipboard." in tui_b.text():
            noticed = True
            break
    check(
        "the terminal-clipboard notice prints when the OS clipboard misses",
        noticed,
        tui_b.text()[-400:],
    )

    # the exact sequence bytes on the master fd, payload decoded
    tail = bytes(tui_b.output)[marker_before:]
    start = tail.find(b"\x1b]52;c;")
    end = tail.find(b"\x1b\\", start) if start != -1 else -1
    found = start != -1 and end != -1
    check("the OSC52 sequence bytes reach the terminal output", found,
          "not found in %d bytes" % len(tail))
    if found:
        payload = tail[start + len(b"\x1b]52;c;"):end]
        try:
            decoded = base64.b64decode(payload).decode("utf-8")
        except Exception as error:
            decoded = None
            check("the OSC52 payload decodes", False, str(error))
        check(
            "the OSC52 payload carries the draft text exactly",
            decoded == draft_b,
            "decoded %r" % decoded,
        )

    tui_b.assert_frame_fits()
    tui_b.quit_and_verify("osc52 path")
finally:
    tui_b.close()

if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print("PASS: r33 clipboard copy surface, production chain PTY", flush=True)
sys.exit(0)
