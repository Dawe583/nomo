#!/usr/bin/env python3
"""r62 PTY verification: reviewer model selection persistence across a
client restart in the production Rust client chain. The operator picks the
reviewer model as text through `/settings refinementModel <id>`; the
workbench validates the id, persists it through the real storage path and
projects it back onto the wire. This driver proves the integration glue the
crate unit tests cannot reach:
  1. the textual patch typed through the real terminal byte stream lands in
     the settings panel exactly as the operator wrote it,
  2. a full client quit and a fresh boot against the same data directory
     restores the same selection, because the workbench re-reads its own
     persisted state rather than any client-side cache,
  3. the restarted surface never falls back to the honest unset wording.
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
spec = importlib.util.spec_from_file_location("nomo_r62_base", BASE)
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


MODEL_ID = "vendor/persist-probe-7"


class ForkTui:
    """PTY-fork child running the production chain with the rust frontend,
    sharing one data directory across restarts exactly like the r53 draft
    driver: persistence lives server-side, so the directory is the state."""

    def __init__(self, directory, columns=120, rows=40):
        self.columns = columns
        self.rows = rows
        self.directory = directory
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

    def send(self, data):
        os.write(self.master, data if isinstance(data, bytes) else data.encode())

    def type(self, text):
        self.send(text)

    def command(self, text):
        self.type(text)
        self.pump(0.25)
        self.send("\r")

    def boot(self, timeout=25):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.pump(0.2)
            if "waiting for snapshot" not in self.text().lower() \
                    and "Waiting for snapshot" not in self.text() \
                    and self.text().strip():
                return True
        return False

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

    def open_settings_selections(self):
        """Open the settings panel and page down to the selections section,
        exactly the r21 key sequence."""
        self.type("S")
        self.pump(1.2)
        for _ in range(6):
            self.send("\x1b[6~")
            self.pump(0.3)

    def close_settings(self):
        self.send("\x1b")
        self.pump(0.6)

    def quit(self, timeout=10):
        """Close any open panel or composer with escape, then q once the
        strip reads NORMAL; returns the exit code or None."""
        self.send("\x1b")
        deadline = time.monotonic() + timeout
        normal = False
        while time.monotonic() < deadline:
            self.pump(0.3)
            early = self.poll()
            if early is not None:
                return early
            text = self.text()
            if "NORMAL" in text and "INSERT" not in text:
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


def main():
    directory = Path(tempfile.mkdtemp(prefix="nomo-r62-restart-"))
    try:
        # --- first boot: choose the reviewer model as text ------------------
        tui = ForkTui(directory)
        try:
            check("first client booted and painted", tui.boot(), tui.dump()[-800:])
            tui.pump(1.0)

            # The unset baseline: the selections section names the honest
            # empty state before the operator chooses anything.
            tui.open_settings_selections()
            text = tui.text()
            check(
                "selections section visible on first boot",
                "selections" in text and "Reviewer model" in text,
                tui.dump()[-1200:],
            )
            check(
                "reviewer model starts unset",
                "(unset" in text and MODEL_ID not in text,
                tui.dump()[-1200:],
            )
            tui.close_settings()

            # The textual choice itself: i opens the composer, the slash
            # patch carries key and value in one line exactly like the
            # operator types it.
            tui.type("i")
            tui.pump(0.4)
            tui.command("/settings refinementModel %s" % MODEL_ID)
            tui.pump(1.5)

            tui.open_settings_selections()
            text = tui.text()
            check(
                "chosen reviewer model paints in the panel",
                MODEL_ID in text,
                tui.dump()[-1200:],
            )
            check(
                "unset wording gone after the choice",
                "(unset" not in text,
                tui.dump()[-1200:],
            )
            tui.close_settings()

            rc = tui.quit()
            check("first client exits clean", rc == 0, "rc=%r" % rc)
        finally:
            tui.close()

        # --- second boot: the selection survives the restart ----------------
        tui2 = ForkTui(directory)
        try:
            check("second client booted", tui2.boot(), tui2.dump()[-800:])
            tui2.pump(1.0)

            tui2.open_settings_selections()
            text = tui2.text()
            check(
                "reviewer model persists across the restart",
                MODEL_ID in text,
                tui2.dump()[-1200:],
            )
            check(
                "no unset fallback after the restart",
                "(unset" not in text,
                tui2.dump()[-1200:],
            )
            tui2.close_settings()

            rc2 = tui2.quit()
            check("second client exits clean", rc2 == 0, "rc=%r" % rc2)
        finally:
            tui2.close()
    finally:
        shutil.rmtree(directory, ignore_errors=True)

    if failures:
        print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)))
        raise SystemExit(1)
    print("r62 reviewer model restart persistence, production chain PTY verification: all checks passed")


if __name__ == "__main__":
    main()
