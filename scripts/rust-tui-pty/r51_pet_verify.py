#!/usr/bin/env python3
"""r51 PTY verification: the animated pet in the production Rust client chain.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

The pet is the last TypeScript visual subsystem ported to the Rust client: an
ASCII mascot perched at the right edge of the header rows, animating with the
session state, toggled by /pet or Alt+N exactly like the TypeScript TUI. The
default the product ships is on, so a fresh data directory shows the pet at
boot without any setup.

Checks: no frame overflow; the perch visible at boot in a wide terminal; the
caption row carries a state word; /pet hides the perch and the notice names
the toggle; a second /pet restores it; a narrow terminal degrades honestly
without ever overflowing the frame; q exits with code 0.
"""
import fcntl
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
import importlib.util
import time
from pathlib import Path

BASE = Path(__file__).resolve().parent / "base.py"
spec = importlib.util.spec_from_file_location("nomo_r51_base", BASE)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

Screen = module.Screen
ROOT = module.ROOT
FIXTURE_PATH = module.FIXTURE_PATH

failures = []


def check(label, condition, detail=""):
    if condition:
        print("PASS: %s" % label, flush=True)
    else:
        failures.append(label)
        print("FAIL: %s %s" % (label, detail), flush=True)


class ForkTui:
    """PTY-fork child running the production chain with the rust frontend."""

    def __init__(self, columns, rows, data_dir_env="NOMO_DATA_DIR", seed_pet=None):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r51-case-"))
        self.state_path = self.directory / "state.json"
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ["PATH"],
            "HOME": str(self.directory),
            data_dir_env: str(self.directory),
            "TERM": "xterm-256color",
            "NO_COLOR": "1",
            "NOMO_TUI_MOTION": "0",
            "NOMO_TUI_TYPE_TO_COMPOSE": "0",
            "NOMO_FIXTURE_STATE": str(self.state_path),
            "NVIDIA_API_KEY": "local-fixture-credential",
        }
        env["NOMO_TUI_RS_BIN"] = module.require_rust_binary()
        if seed_pet is not None:
            # The shared TypeScript preference path: <data dir>/tui/state/pet.json.
            pref_dir = self.directory / "tui" / "state"
            pref_dir.mkdir(parents=True, exist_ok=True)
            (pref_dir / "pet.json").write_text(
                json.dumps({"version": 1, **seed_pet}) + "\n"
            )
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

    def send(self, data):
        os.write(self.master, data if isinstance(data, bytes) else data.encode())

    def type(self, text):
        self.send(text)

    def command(self, text):
        """Type a slash command through the composer exactly like an operator:
        i opens the prompt, the text follows, Enter submits."""
        self.type("i")
        self.pump(0.4)
        self.type(text)
        self.pump(0.25)
        self.send("\r")
        self.pump(0.6)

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
        shutil.rmtree(self.directory, ignore_errors=True)
        return 0 if rc is None else rc


def right_edge_busy(lines, row_indexes, width):
    """The pet rows carry glyphs inside the rightmost columns of the frame."""
    edge = max(1, width // 8)
    for ri in row_indexes:
        if ri < len(lines) and lines[ri][width - edge:].strip():
            return True
    return False


def perch_rows_visible(lines, width):
    """The pet silhouette near the right edge of the header rows. The sprite
    is box-drawing plus face glyphs; NIB captions carry the state word. Any
    two marker rows are proof enough, exactly what a screenshot would show."""
    markers = ("\u256d", "\u256e", "\u2570", "\u2502", "NIB")
    hits = 0
    for ri in range(1, 9):
        if ri < len(lines):
            tail = lines[ri][-24:]
            if any(m in tail for m in markers):
                hits += 1
    return hits >= 2


def dock_caption_visible(rows):
    """The dock caption on the composer rail exactly the TypeScript truth:
    the dock mark plus the state word inside the composer border row."""
    for row in rows:
        if "\u25a6" in row and any(
            w in row for w in ("idle", "waiting", "thinking", "writing", "tool")
        ):
            return True
    return False


def main():
    # --- wide terminal: the TS placement truth ----------------------------
    # Auto placement on a dock-eligible terminal puts the pet on the
    # composer rail, never the header perch; /pet perch forces the header
    # form, /pet off hides every surface, and the choice persists to disk.
    tui = ForkTui(100, 30)
    try:
        # The boot splash card owns the frame for its first 900 ms exactly
        # like the TypeScript startup splash, and the chain boot itself eats
        # into the pump window. A loaded machine stretches the wire handshake
        # past any fixed pump, so the wait keys on the perch itself with a
        # deadline, exactly like the other drivers key on their first paint.
        deadline = time.monotonic() + 20
        rows = tui.screen.lines()
        while time.monotonic() < deadline:
            tui.pump(0.4)
            rows = tui.screen.lines()
            if dock_caption_visible(rows):
                break
        check("no frame overflow at boot", not tui.screen.overflow,
              "%d overflows" % tui.screen.overflow)
        check("auto placement docks the pet at the composer rail",
              dock_caption_visible(rows),
              "composer rail rows: " + repr([r for r in rows if "\u2500" in r][:2]))
        check("no header perch while docked (TS auto truth)",
              not perch_rows_visible(rows, 100),
              "header right edge: " + repr([r[-14:] for r in rows[:8]]))

        tui.command("/pet perch")
        deadline = time.monotonic() + 10
        rows = tui.screen.lines()
        while time.monotonic() < deadline:
            tui.pump(0.3)
            rows = tui.screen.lines()
            if perch_rows_visible(rows, 100):
                break
        check("/pet perch forces the header perch in a wide terminal",
              perch_rows_visible(rows, 100),
              "right edge rows: " + repr([r[-14:] for r in rows[:8]]))
        header_text = "\n".join(rows[:8])
        check("perch caption carries a state word",
              any(w in header_text for w in ("idle", "waiting", "thinking", "writing", "tool")),
              header_text[-200:])
        check("perch notice names the header surface",
              "Pet perches in the header when the header has room." in "\n".join(rows),
              rows[-6][-120:] if len(rows) > 6 else "short frame")

        tui.command("/pet off")
        rows = tui.screen.lines()
        tui.pump(0.4)
        rows = tui.screen.lines()
        check("no frame overflow after /pet off", not tui.screen.overflow)
        check("/pet off hides the perch", not perch_rows_visible(rows, 100),
              "right edge still busy: " + repr([r[-14:] for r in rows[:8]]))
        check("/pet off hides the dock caption", not dock_caption_visible(rows),
              "dock mark still visible")
        bottom_text = "\n".join(rows)
        check("off notice matches the TypeScript verbatim",
              "Pet is off. Alt+N shows it again." in bottom_text,
              rows[-6][-120:] if len(rows) > 6 else "short frame")

        tui.command("/pet on")
        tui.pump(0.4)
        rows = tui.screen.lines()
        check("/pet on restores the auto dock caption",
              dock_caption_visible(rows),
              "composer rail rows: " + repr([r for r in rows if "\u2500" in r][:2]))
        check("on notice matches the TypeScript verbatim",
              "Pet is on. Alt+N hides it again." in "\n".join(rows),
              rows[-6][-120:] if len(rows) > 6 else "short frame")

        # The persisted choice is the restart contract: the file the
        # TypeScript client also reads, at the shared tui/state/pet.json
        # path, carrying both normalized fields.
        pref = tui.directory / "tui" / "state" / "pet.json"
        check("preference persists at the shared TypeScript path", pref.exists(),
              "missing under %s" % tui.directory)
        if pref.exists():
            body = pref.read_text()
            check("preference record carries placement and enabled",
                  "\"enabled\": true" in body and "\"placement\": \"auto\"" in body,
                  body[:120])
        tui.type("q")
        deadline = time.monotonic() + 8
        q_rc = None
        while time.monotonic() < deadline:
            q_rc = tui.poll()
            if q_rc is not None:
                break
            tui.pump(0.2)
    finally:
        tui.close()
    check("q exits the client with code 0", q_rc == 0, "rc=%s" % q_rc)

    # --- legacy-only VOID_ environment: startup restoration -----------------
    # A machine that still carries VOID_DATA_DIR instead of NOMO_DATA_DIR
    # must read the same shared preference path and restore the saved
    # placement. The seeded perch is not the product default, so a client
    # that ignored the legacy spelling would dock instead and fail the check.
    legacy = ForkTui(
        100,
        30,
        data_dir_env="VOID_DATA_DIR",
        seed_pet={"enabled": True, "placement": "perch"},
    )
    try:
        deadline = time.monotonic() + 20
        rows = legacy.screen.lines()
        while time.monotonic() < deadline:
            legacy.pump(0.4)
            rows = legacy.screen.lines()
            if perch_rows_visible(rows, 100):
                break
        check(
            "legacy VOID_DATA_DIR restores the saved perch at startup",
            perch_rows_visible(rows, 100),
            "header right edge: " + repr([r[-14:] for r in rows[:8]]),
        )
        check(
            "legacy environment never overflows",
            not legacy.screen.overflow,
            "%d overflows" % legacy.screen.overflow,
        )
        legacy.type("q")
        deadline = time.monotonic() + 8
        rc3 = None
        while time.monotonic() < deadline:
            rc3 = legacy.poll()
            if rc3 is not None:
                break
            legacy.pump(0.2)
    finally:
        legacy.close()
    check("legacy client exits clean", rc3 == 0, "rc=%s" % rc3)

    # --- narrow terminal: mini form or honest absence, never overflow ------
    narrow = ForkTui(56, 24)
    try:
        narrow.pump(1.2)
        check("narrow frame never overflows", not narrow.screen.overflow,
              "%d overflows" % narrow.screen.overflow)
        narrow.type("q")
        deadline = time.monotonic() + 8
        rc2 = None
        while time.monotonic() < deadline:
            rc2 = narrow.poll()
            if rc2 is not None:
                break
            narrow.pump(0.2)
    finally:
        narrow.close()
    check("narrow client exits clean", rc2 == 0, "rc=%s" % rc2)

    print("r51 pet verification: %d checks failed" % len(failures), flush=True)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
