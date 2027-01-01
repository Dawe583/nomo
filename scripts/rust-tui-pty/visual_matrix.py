#!/usr/bin/env python3
"""visual_matrix.py - PTY visual-capture driver for the rust TUI polish waves.

Captures reconstructed text screens (the same VT-emulator reconstruction the
r*.py drivers assert on) for the scenario x width x theme matrix and writes
them as human-readable text files under ``evidence/``:

    evidence/<label>-<scenario>-<width>x<height>[-theme].txt

The matrix is tiered, not the full cross product:

  * every scenario at 120x40 in the default theme
  * core scenarios (boot, models, prompted-transcript) at 40/80/200 wide
  * boot and models at 120x40 in solarized-light and solarized-dark

Determinism contract: the fixture catalog is fixed (extracted from r50 so the
picker is populated), NOMO_TUI_MOTION=0, terminal sizes are fixed, and every
capture ends in a settle phase that pumps until the screen stops changing.

Usage: python3 scripts/rust-tui-pty/visual_matrix.py [label]

The label defaults to "before" - the pre-polish baseline. Run with a different
label (e.g. "after") after polish work lands and diff the evidence directories.
"""
import fcntl
import importlib.util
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
import time
from datetime import datetime, timezone
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPT_DIR))

BASE = SCRIPT_DIR / "base.py"
spec = importlib.util.spec_from_file_location("nomo_visual_matrix_base", BASE)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

Screen = module.Screen
ROOT = module.ROOT
BINARY = module.require_rust_binary()

EVIDENCE = SCRIPT_DIR / "evidence"

# --------------------------------------------------------------------------
# Fixture: reuse the r50 rich-catalog projection so the picker, the boot
# surface and the transcript are populated with deterministic data. Extracted
# from the driver source the same way the scratch capture tool does, so this
# file never drifts from the contract the r50 assertions pin.
# --------------------------------------------------------------------------
_r50_source = (SCRIPT_DIR / "r50_models_visual_verify.py").read_text()
try:
    _start = _r50_source.index('FIXTURE = """') + len('FIXTURE = """')
    _end = _r50_source.index('""".replace("__WORKBENCH__"')
except ValueError:
    raise SystemExit(
        "visual_matrix: could not extract the FIXTURE js from "
        "r50_models_visual_verify.py - the extraction markers changed."
    )
FIXTURE_JS = _r50_source[_start:_end].replace(
    "__WORKBENCH__", (ROOT / "packages/workbench/src/index.ts").as_uri()
)
FIXTURE_DIR = Path(tempfile.mkdtemp(prefix="nomo-visual-matrix-fixture-"))
FIXTURE_PATH = FIXTURE_DIR / "fixture.mjs"
FIXTURE_PATH.write_text(FIXTURE_JS)

GIT_HEAD = subprocess.run(
    ["git", "rev-parse", "HEAD"], cwd=str(ROOT), capture_output=True, text=True
).stdout.strip() or "unknown"
BINARY_MTIME = datetime.fromtimestamp(
    os.path.getmtime(BINARY), tz=timezone.utc
).isoformat()

ROWS = 40  # uniform height: width is the single variable in the tier matrix

SCENARIOS_ALL = [
    "boot",
    "models",
    "models-filtered",
    "slashmenu",
    "prompt",
    "prompted-transcript",
    "help",
    "theme-picker",
]
SCENARIOS_CORE = ["boot", "models", "prompted-transcript"]
THEMES = ["solarized-light", "solarized-dark"]


def matrix():
    """The tiered capture matrix as (scenario, width, height, theme) jobs."""
    jobs = []
    for scenario in SCENARIOS_ALL:
        jobs.append((scenario, 120, ROWS, None))
    for width in (40, 80, 200):
        for scenario in SCENARIOS_CORE:
            jobs.append((scenario, width, ROWS, None))
    for theme in THEMES:
        for scenario in ("boot", "models"):
            jobs.append((scenario, 120, ROWS, theme))
    return jobs


class Tui:
    """One PTY-forked production-chain client at a fixed terminal size."""

    def __init__(self, columns, rows, theme=None):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-visual-matrix-"))
        (self.directory / "data").mkdir()
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": str(self.directory),
            "TERM": "xterm-256color",
            "NOMO_TUI_MOTION": "0",
            "NOMO_TUI_TYPE_TO_COMPOSE": "0",
            "NOMO_DATA_DIR": str(self.directory / "data"),
            "NOMO_TUI_RS_BIN": BINARY,
            "NVIDIA_API_KEY": "local-fixture-credential",
        }
        if theme:
            env["NOMO_TUI_THEME"] = theme
        argv = [
            "node", "--import", str(FIXTURE_PATH),
            "packages/cli/bin/nomo.mjs", "tui",
        ]
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(str(ROOT))
            os.execvpe(argv[0], argv, env)
        self.pid = pid
        self.master = fd
        fcntl.ioctl(
            fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0)
        )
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

    def boot(self, seconds=30):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.pump(0.2)
            if (
                "waiting for snapshot" not in self.text()
                and "i prompt" in self.text()
                and "q quit" in self.text()
            ):
                return True
        return False

    def command(self, text, seconds=0.5):
        self.type("i")
        self.pump(0.3)
        self.type(text)
        self.pump(0.2)
        self.send("\r")
        self.pump(seconds)

    def wait_for(self, needle, seconds, what):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.pump(0.2)
            if needle in self.text():
                return True
        print(
            "TIMEOUT waiting for %s; tail=%s" % (what, self.text()[-1200:]),
            flush=True,
        )
        return False

    def settle(self, seconds=4.0):
        """Pump until two consecutive polls paint the identical screen."""
        deadline = time.monotonic() + seconds
        last = None
        stable = 0
        while time.monotonic() < deadline:
            self.pump(0.25)
            now = self.text()
            if now == last:
                stable += 1
                if stable >= 2:
                    return
            else:
                stable = 0
            last = now

    def quit(self):
        try:
            self.send("q")
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                self.pump(0.2)
                done, _status = os.waitpid(self.pid, os.WNOHANG)
                if done:
                    return
        except OSError:
            pass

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


def drive(tui, scenario):
    """Drive one scenario to its capture state. Returns False on a timeout."""
    if scenario == "boot":
        pass
    elif scenario in ("models", "models-filtered"):
        tui.command("/model fixture-model", 0.6)
        # Width-safe needle: at 40 cols the notice clips at the terminal
        # edge ("…fixture-mo"), so match the head of the sentence only.
        if not tui.wait_for("next sessions will use model", 10, "the /model selection notice"):
            return False
        tui.command("/models", 0.8)
        if not tui.wait_for("model (new sessions)", 15, "the model picker"):
            return False
        if scenario == "models-filtered":
            tui.type("fixture-l")
            if not tui.wait_for("1/3", 8, "the filtered match badge"):
                return False
    elif scenario == "slashmenu":
        tui.type("i")
        tui.pump(0.4)
        tui.type("/")
        tui.pump(0.8)
    elif scenario == "prompt":
        tui.type("i")
        tui.pump(0.5)
        tui.type("hello wor")
        tui.pump(0.6)
    elif scenario == "prompted-transcript":
        tui.type("i")
        tui.pump(0.4)
        tui.type("what is the ledger sync status")
        tui.pump(0.4)
        tui.send("\r")
        if not tui.wait_for("JSON REPLY", 12, "the fixture assistant reply"):
            return False
        tui.pump(0.5)
    elif scenario == "help":
        tui.command("/help", 1.0)
    elif scenario == "theme-picker":
        tui.command("/theme", 1.0)
    else:
        raise SystemExit("visual_matrix: unknown scenario %s" % scenario)
    tui.settle()
    return True


def frame(lines, columns):
    """Screen lines inside a column-ruler frame, aligned to a 4-wide gutter."""
    tens = "".join(str((i // 10) % 10) for i in range(columns))
    units = "".join(str(i % 10) for i in range(columns))
    out = ["    " + tens, "    " + units, "    +" + "-" * columns + "+"]
    for index, line in enumerate(lines):
        out.append("%3d|%s|" % (index, line))
    out.append("    +" + "-" * columns + "+")
    return out


def capture(job, label):
    scenario, width, height, theme = job
    name = "%s-%s-%dx%d" % (label, scenario, width, height)
    if theme:
        name += "-" + theme
    path = EVIDENCE / (name + ".txt")
    started = time.monotonic()
    tui = Tui(width, height, theme=theme)
    status = "ok"
    try:
        if not tui.boot():
            status = "boot-failed"
        elif not drive(tui, scenario):
            status = "drive-timeout"
    finally:
        lines = list(tui.screen.lines())
        tui.quit()
        tui.close()
    header = [
        "# nomo-tui visual capture - %s" % name,
        "# scenario: %s   size: %dx%d   theme: %s   label: %s"
        % (scenario, width, height, theme or "default", label),
        "# binary: %s" % BINARY,
        "# binary mtime: %s" % BINARY_MTIME,
        "# git HEAD: %s" % GIT_HEAD,
        "# captured: %s   status: %s"
        % (datetime.now(timezone.utc).isoformat(), status),
        "# env: NOMO_TUI_MOTION=0 TERM=xterm-256color"
        + (" NOMO_TUI_THEME=%s" % theme if theme else ""),
        "",
    ]
    path.write_text("\n".join(header + frame(lines, width)) + "\n")
    return name, status, time.monotonic() - started


def main():
    label = sys.argv[1] if len(sys.argv) > 1 else "before"
    if not label.replace("-", "").replace("_", "").isalnum():
        raise SystemExit("visual_matrix: label must be alphanumerics/-/_")
    EVIDENCE.mkdir(exist_ok=True)
    jobs = matrix()
    print(
        "visual_matrix: %d captures, label %r, binary %s (mtime %s), HEAD %s"
        % (len(jobs), label, BINARY, BINARY_MTIME, GIT_HEAD[:12]),
        flush=True,
    )
    run_start = time.monotonic()
    failures = []
    for job in jobs:
        name, status, elapsed = capture(job, label)
        mark = "ok " if status == "ok" else "BAD"
        print(
            "%s %-52s %5.1fs" % (mark, name, elapsed), flush=True
        )
        if status != "ok":
            failures.append("%s (%s)" % (name, status))
    total = time.monotonic() - run_start
    print(
        "visual_matrix: %d/%d captures written to %s in %.1fs"
        % (len(jobs) - len(failures), len(jobs), EVIDENCE, total),
        flush=True,
    )
    shutil.rmtree(FIXTURE_DIR, ignore_errors=True)
    shutil.rmtree(module.SCRATCH, ignore_errors=True)
    if failures:
        print("FAILED: %s" % ", ".join(failures), flush=True)
        sys.exit(1)
    print("visual_matrix PASS", flush=True)


if __name__ == "__main__":
    main()
