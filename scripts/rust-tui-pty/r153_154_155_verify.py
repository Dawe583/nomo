#!/usr/bin/env python3
"""r153/r154/r155 PTY verification in the production Rust TUI chain.

#153 /theme save remembers the current color palette in a versioned local
record; /theme forget removes it without switching the session palette;
plain switching and /theme reset stay session-only; NOMO_TUI_THEME wins;
invalid or unwritable state falls back safely; monochrome stays spanless.
#154 Retry base delay renders 100ms/1000ms/60000ms in wide and compact
Settings at 30x8, 30x12, 69x24, 70x24 and 80x24 under both symbol presets,
while the native editor keeps the raw integer and applies it.
#155 compact Help paints a fitting Help/Esc indicator below 24x8, freezes
keyboard and wheel scrolling, restores the exact Help position on growth,
keeps an unsent draft intact, and clips safely in tiny viewports.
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
    def __init__(self, directory, columns=80, rows=24, env_overrides=None):
        self.columns = columns
        self.rows = rows
        self.directory = directory
        self.state_path = self.directory / "state.json"
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ.get("PATH", ""),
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
        for key, value in (env_overrides or {}).items():
            if value is None:
                env.pop(key, None)
            else:
                env[key] = value
        env["NOMO_TUI_RS_BIN"] = module.require_rust_binary()
        argv = [
            "node",
            "--import",
            str(module.FIXTURE_PATH),
            "packages/cli/bin/nomo.mjs",
            "tui",
            "--frontend",
            "rust",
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

    def text(self):
        return self.screen.text()

    def send(self, data):
        os.write(self.master, data if isinstance(data, bytes) else data.encode())

    def type(self, text):
        self.send(text)

    def slash(self, command, wait=0.7):
        self.type("i")
        self.pump(0.35)
        self.type(command)
        self.pump(0.25)
        self.send("\r")
        self.pump(wait)

    def resize(self, columns, rows):
        if columns == self.columns and rows == self.rows:
            self.pump(0.2)
            return
        self.columns = columns
        self.rows = rows
        fcntl.ioctl(
            self.master, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0)
        )
        self.screen = Screen(columns, rows)
        os.kill(self.pid, signal.SIGWINCH)
        self.pump(0.8)

    def wait_for(self, predicate, timeout=5.0, interval=0.05):
        deadline = time.monotonic() + timeout
        while True:
            self.pump(interval)
            if predicate():
                return True
            if time.monotonic() >= deadline:
                return False

    def boot(self, timeout=25):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.pump(0.2)
            text = self.text()
            if text.strip() and "waiting for snapshot" not in text.lower():
                return True
        return False

    def state(self):
        try:
            return json.loads(self.state_path.read_text())
        except Exception:
            return {}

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
        return "\n".join(
            "%2d|%s" % (i, line) for i, line in enumerate(self.screen.lines())
        )

    def quit(self, timeout=10):
        self.send("\x1b")
        deadline = time.monotonic() + timeout
        normal = False
        while time.monotonic() < deadline:
            self.pump(0.3)
            early = self.poll()
            if early is not None:
                return early
            if "NORMAL" in self.text() and "INSERT" not in self.text():
                normal = True
                break
        if not normal:
            return None
        self.type("q")
        while time.monotonic() < deadline:
            polled = self.poll()
            if polled is not None:
                return polled
            self.pump(0.2)
        return None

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


def theme_detail(tui):
    tui.slash("/theme", 0.7)
    text = tui.text()
    tui.send("\x1b")
    tui.pump(0.4)
    return text


def theme_record(directory):
    path = directory / "tui" / "state" / "theme.json"
    if not path.exists():
        return None
    return json.loads(path.read_text())


def test_153(directory):
    # Fresh boot: default palette and no record.
    tui = ForkTui(directory)
    try:
        check("153 fresh client boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.6)
        check(
            "153 starts from default",
            "THEME: color default" in theme_detail(tui),
            tui.dump()[-1000:],
        )
        check(
            "153 no saved record initially",
            not (directory / "tui" / "state" / "theme.json").exists(),
        )
        tui.slash("/theme solarized-dark")
        check(
            "153 switch is session notice",
            "color solarized-dark for this session" in tui.text(),
            tui.dump()[-800:],
        )
        check("153 switch does not write a record", theme_record(directory) is None)
        tui.slash("/theme save")
        check(
            "153 save persists versioned palette id",
            theme_record(directory) == {"version": 1, "theme": "solarized-dark"},
            theme_record(directory),
        )
        check(
            "153 save notice visible",
            "saved as the launch default" in tui.text(),
            tui.dump()[-900:],
        )
        tui.slash("/theme paper")
        check(
            "153 plain switch leaves record",
            theme_record(directory) == {"version": 1, "theme": "solarized-dark"},
        )
        tui.slash("/theme reset")
        check(
            "153 reset leaves record",
            theme_record(directory) == {"version": 1, "theme": "solarized-dark"},
        )
        check(
            "153 reset returns to launch default",
            "THEME: color solarized-dark" in theme_detail(tui),
            tui.dump()[-900:],
        )
        rc = tui.quit()
        check("153 first client exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()

    # Restart: the saved palette is the launch default, monochrome stays spanless.
    tui = ForkTui(
        directory,
        env_overrides={"NO_COLOR": None, "FORCE_COLOR": "1", "NOMO_TUI_COLOR": "0"},
    )
    try:
        check("153 monochrome restart boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.6)
        check(
            "153 saved palette restored on restart",
            "THEME: color solarized-dark" in theme_detail(tui),
            tui.dump()[-900:],
        )
        raw = bytes(tui.output)
        check(
            "153 monochrome with saved palette emits no color escapes",
            b"\x1b[38;2;" not in raw and b"\x1b[38;5;" not in raw,
            "output=%r" % raw[-300:],
        )
        rc = tui.quit()
        check("153 monochrome restart exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()

    # Explicit valid NOMO_TUI_THEME wins over the saved palette.
    tui = ForkTui(directory, env_overrides={"NOMO_TUI_THEME": "paper"})
    try:
        check("153 env override boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.5)
        check(
            "153 env override wins over saved",
            "THEME: color paper" in theme_detail(tui),
            tui.dump()[-900:],
        )
        rc = tui.quit()
        check("153 env override exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()

    # Forget removes the default without switching the current session.
    tui = ForkTui(directory)
    try:
        check("153 forget client boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.5)
        tui.slash("/theme dark")
        tui.slash("/theme forget")
        check(
            "153 forget notice visible",
            "saved color theme removed" in tui.text(),
            tui.dump()[-900:],
        )
        check("153 forget removes record", theme_record(directory) is None)
        check(
            "153 forget keeps session palette",
            "THEME: color dark" in theme_detail(tui),
            tui.dump()[-900:],
        )
        rc = tui.quit()
        check("153 forget client exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()

    # After forget a fresh boot is back to the default.
    tui = ForkTui(directory)
    try:
        check("153 post-forget clamp boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.5)
        check(
            "153 forgot default stays gone",
            "THEME: color default" in theme_detail(tui),
            tui.dump()[-900:],
        )
        rc = tui.quit()
        check("153 post-forget exit clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()

    # Invalid/unsupported record falls back safely.
    record_path = directory / "tui" / "state" / "theme.json"
    record_path.write_text('{"version": 1, "theme": "neon"}\n')
    tui = ForkTui(directory)
    try:
        check("153 invalid record client boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.5)
        check(
            "153 unsupported palette falls back",
            "THEME: color default" in theme_detail(tui),
            tui.dump()[-900:],
        )
        rc = tui.quit()
        check("153 invalid record exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()
    record_path.write_text("{not json\n")
    tui = ForkTui(directory)
    try:
        check("153 malformed record client boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.5)
        check(
            "153 malformed record falls back",
            "THEME: color default" in theme_detail(tui),
            tui.dump()[-900:],
        )
        rc = tui.quit()
        check("153 malformed record exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()

    # Unwritable state: save/forget report failure without reverting the theme.
    record_path.unlink()
    record_path.mkdir()
    tui = ForkTui(directory)
    try:
        check("153 unwritable client boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.5)
        tui.slash("/theme solarized-dark")
        tui.slash("/theme save")
        check(
            "153 unwritable save reports failure",
            "could not save color theme" in tui.text(),
            tui.dump()[-900:],
        )
        check(
            "153 failed save keeps palette",
            "THEME: color solarized-dark" in theme_detail(tui),
            tui.dump()[-900:],
        )
        tui.slash("/theme forget")
        check(
            "153 unwritable forget reports failure",
            "could not remove saved color theme" in tui.text(),
            tui.dump()[-900:],
        )
        check(
            "153 failed forget keeps palette",
            "THEME: color solarized-dark" in theme_detail(tui),
            tui.dump()[-900:],
        )
        rc = tui.quit()
        check("153 unwritable client exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()


def open_settings_filtered(tui, query="retryBaseDelayMs"):
    tui.type("i")
    tui.pump(0.2)
    tui.type("/settings")
    tui.pump(0.1)
    tui.send("\r")
    tui.wait_for(lambda: "HARNESS SETTINGS" in tui.text())
    tui.type(query)
    tui.wait_for(lambda: "Retry base" in tui.text())


def close_settings(tui):
    tui.send("\x15")
    tui.pump(0.2)
    tui.send("\x1b")
    tui.wait_for(lambda: "HARNESS SETTINGS" not in tui.text())


def test_154(directory):
    rm_dir = directory / "154"
    rm_dir.mkdir(parents=True, exist_ok=True)
    tui = ForkTui(rm_dir, columns=80, rows=24)
    try:
        check("154 client boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.6)

        # Editor round-trip through the native Settings screen: 1000 -> 100 -> 60000 -> 1000.
        open_settings_filtered(tui)
        text = tui.text()
        check(
            "154 wide panel shows 1000ms",
            "1000ms" in text and "Retry base" in text,
            tui.dump()[-1000:],
        )
        tui.send("\r")
        tui.pump(0.7)
        editor = tui.text()
        check(
            "154 editor pre-fills raw 1000",
            "1000" in editor and "1000ms" not in editor,
            tui.dump()[-1100:],
        )
        tui.send("\x15")
        tui.pump(0.3)
        tui.type("100")
        tui.pump(0.3)
        tui.send("\r")
        tui.pump(1.2)
        check(
            "154 editor applies 100 (display 100ms)",
            "100ms" in tui.text(),
            tui.dump()[-1100:],
        )
        tui.send("\r")
        tui.pump(0.7)
        editor = tui.text()
        check(
            "154 editor pre-fills raw 100",
            "100" in editor and "100ms" not in editor,
            tui.dump()[-1100:],
        )
        tui.send("\x1b")
        tui.pump(0.5)
        close_settings(tui)

        for value in (60000, 1000):
            tui.slash("/settings retryBaseDelayMs %d" % value, 1.2)
            open_settings_filtered(tui)
            check(
                "154 slash-set %d displays %dms" % (value, value),
                ("%dms" % value) in tui.text(),
                tui.dump()[-1000:],
            )
            tui.send("\r")
            tui.pump(0.7)
            editor = tui.text()
            check(
                "154 editor pre-fills raw %d" % value,
                str(value) in editor and ("%dms" % value) not in editor,
                tui.dump()[-1100:],
            )
            tui.send("\x1b")
            tui.pump(0.4)
            close_settings(tui)

        # Display at every required size and with both symbol presets for
        # 100, 1000 and 60000.
        sizes = [(30, 8), (30, 12), (69, 24), (70, 24), (80, 24)]
        for value in (100, 1000, 60000):
            tui.slash("/settings retryBaseDelayMs %d" % value, 1.2)
            for preset in ("unicode", "ascii"):
                tui.slash("/theme %s" % preset, 0.5)
                for columns, rows in sizes:
                    tui.resize(columns, rows)
                    open_settings_filtered(tui)
                    text = tui.text()
                    label = "154 value %d at %dx%d (%s)" % (
                        value,
                        columns,
                        rows,
                        preset,
                    )
                    check(
                        label + " shows %dms and Retry base" % value,
                        ("%dms" % value) in text and "Retry base" in text,
                        tui.dump()[-1000:],
                    )
                    close_settings(tui)
                tui.resize(80, 24)
        tui.slash("/settings retryBaseDelayMs 1000", 1.2)
        rc = tui.quit()
        check("154 client exits clean", rc == 0, "rc=%r\n%s" % (rc, tui.dump()[-900:]))
    finally:
        tui.close()


def test_155(directory):
    # First run: preserve an unsent draft, open Help, scroll, shrink and grow.
    tui = ForkTui(directory / "155", columns=80, rows=24)
    try:
        check("155 client boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.6)
        tui.type("i")
        tui.pump(0.35)
        tui.type("unsent draft text")
        tui.pump(0.4)
        tui.send("\x1b")
        tui.pump(0.5)
        check(
            "155 unsent draft is preserved before Help",
            "Resume draft" in tui.text(),
            tui.dump()[-800:],
        )
        tui.send("?")
        tui.pump(0.8)
        normal = tui.text()
        check(
            "155 Help opens at 80x24",
            "? help" in normal and "Esc close" in normal,
            tui.dump()[-900:],
        )
        tui.send("\x1b[6~")  # PgDn
        tui.pump(0.7)
        scrolled = tui.text()
        check(
            "155 PgDn moved Help to a nonzero position",
            scrolled != normal,
            tui.dump()[-900:],
        )
        before_compact = scrolled

        # Width-only compact 23x8.
        tui.resize(23, 8)
        compact = tui.text()
        check(
            "155 23x8 paints compact indicator",
            "? help" in compact and "Esc" in compact,
            tui.dump(),
        )
        tui.send("\x1b[6~")  # PgDn while compact
        tui.pump(0.4)
        tui.send("\x1b[B")  # Down while compact
        tui.pump(0.4)
        tui.send("\x1b[<65;10;3M")  # wheel up while compact
        tui.pump(0.4)
        check(
            "155 compact view keeps the fitting indicator",
            "? help" in tui.text() and "Esc" in tui.text(),
            tui.dump(),
        )
        # Height-only 24x7, then normal boundary 24x8.
        tui.resize(24, 7)
        compact_h = tui.text()
        check(
            "155 24x7 paints compact indicator",
            "? help" in compact_h and "Esc" in compact_h,
            tui.dump(),
        )
        tui.resize(24, 8)
        boundary = tui.text()
        check(
            "155 24x8 is the normal full Help boundary",
            "? help" in boundary
            and ("Esc close" in boundary or "Esc back" in boundary)
            and ("PgUp/PgDn" in boundary or "PgUp" in boundary),
            tui.dump(),
        )
        # Tiny viewports clip safely and keep Escape available when it fits.
        for columns, rows in [(20, 4), (10, 2), (8, 2), (5, 1), (1, 1)]:
            tui.resize(columns, rows)
            text = tui.text()
            check(
                "155 %dx%d stays painted" % (columns, rows),
                text.strip() != "",
                tui.dump(),
            )
            check(
                "155 %dx%d no renderer overflow" % (columns, rows),
                tui.screen.overflow == 0,
                "overflow=%d" % tui.screen.overflow,
            )
            if columns >= 8:
                check(
                    "155 %dx%d keeps Esc" % (columns, rows), "Esc" in text, tui.dump()
                )
        # Grow back: the same Help position as before the shrink returns.
        tui.resize(80, 24)
        grown = tui.text()
        check(
            "155 grown Help restores the exact position",
            grown == before_compact,
            "before=%r\ngrown=%r" % (before_compact, grown),
        )
        # Escape returns to the intact unsent draft without sending it; the
        # composer keeps the draft collapsed until Tab resumes it.
        tui.send("\x1b")
        tui.pump(0.7)
        restored = tui.text()
        check(
            "155 Escape returns to the preserved draft",
            "Resume draft" in restored,
            tui.dump()[-900:],
        )
        tui.send("\t")
        tui.pump(0.5)
        resumed = tui.text()
        check(
            "155 resumed draft is intact",
            "unsent draft text" in resumed,
            tui.dump()[-900:],
        )
        state = tui.state()
        check(
            "155 draft was never sent",
            not state.get("prompts") and not state.get("requests"),
            "state=%r" % state,
        )
        rc = tui.quit()
        check("155 client exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()

    # Separate fresh run: compact Help opened directly from a draft, Escape
    # while compact returns the intact draft.
    tui = ForkTui(directory / "155b", columns=23, rows=8)
    try:
        check("155 compact client boots", tui.boot(), tui.dump()[-600:])
        tui.pump(0.6)
        tui.type("i")
        tui.pump(0.35)
        tui.type("compact unsent draft")
        tui.pump(0.4)
        tui.send("\x1b")
        tui.pump(0.5)
        tui.send("?")
        tui.pump(0.7)
        compact = tui.text()
        check(
            "155 compact Help opens with indicator",
            "help" in compact and "Esc" in compact,
            tui.dump(),
        )
        tui.send("\x1b[6~")
        tui.pump(0.4)
        tui.send("\x1b[<65;10;3M")
        tui.pump(0.4)
        tui.send("\x1b")
        tui.pump(0.7)
        restored = tui.text()
        check(
            "155 compact Escape restores the preserved draft",
            "Resume draft" in restored,
            tui.dump(),
        )
        tui.send("\t")
        tui.pump(0.5)
        resumed = tui.text()
        check(
            "155 compact resumed draft is intact",
            "compact unsent draft" in resumed,
            tui.dump(),
        )
        state = tui.state()
        check(
            "155 compact draft was never sent",
            not state.get("prompts") and not state.get("requests"),
            "state=%r" % state,
        )
        rc = tui.quit()
        check("155 compact client exits clean", rc == 0, "rc=%r" % rc)
    finally:
        tui.close()


def main():
    root = Path(tempfile.mkdtemp(prefix="nomo-r153-154-155-"))
    try:
        test_153(root / "153")
        test_154(root)
        test_155(root / "155root")
    finally:
        shutil.rmtree(root, ignore_errors=True)
    if failures:
        print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)))
        raise SystemExit(1)
    print("r153/r154/r155 production chain PTY verification: all checks passed")


if __name__ == "__main__":
    main()
