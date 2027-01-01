#!/usr/bin/env python3
"""Narrow-terminal panel degradation verification: every wire panel must
render at 40x14 without frame overflow. Honest degradation means clipped or
simplified content, never corrupted frames or control-sequence bleed."""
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


directory = Path(tempfile.mkdtemp(prefix="nomo-narrow-"))
env = {
    "PATH": os.environ["PATH"],
    "HOME": str(directory),
    "NOMO_DATA_DIR": str(directory),
    "TERM": "xterm-256color",
    "NO_COLOR": "1",
    "NOMO_TUI_MOTION": "0",
    "NOMO_TUI_TYPE_TO_COMPOSE": "0",
    "NOMO_FIXTURE_STATE": str(directory / "state.json"),
    "NOMO_FIXTURE_LEDGER_SEED": "1",
    "NVIDIA_API_KEY": "local-fixture-credential",
}
env["NOMO_TUI_RS_BIN"] = module.require_rust_binary()
argv = ["node", "--import", str(module.FIXTURE_PATH),
        "packages/cli/bin/nomo.mjs", "tui", "--frontend", "rust"]
cols, rows = 40, 14
pid, fd = pty.fork()
if pid == 0:
    os.chdir(str(ROOT))
    os.execvpe(argv[0], argv, env)
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
os.kill(pid, signal.SIGWINCH)

screen = Screen(cols, rows)
output = bytearray()

def pump(seconds=0.2):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if not select.select([fd], [], [], 0.02)[0]:
            continue
        try:
            chunk = os.read(fd, 65536)
        except OSError:
            return
        if not chunk:
            return
        output.extend(chunk)
        screen.feed(chunk)

try:
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        pump(0.2)
        if "waiting for snapshot" not in screen.text() and screen.text().strip():
            booted = True
            break
    check("client booted at 40x14", booted)

    os.write(fd, b"i")
    pump(0.4)
    os.write(fd, b"narrow check")
    pump(0.3)
    os.write(fd, b"\r")
    time.sleep(2)
    pump(2)

    for key, name in [(b"D", "documents"), (b"S", "settings"), (b"l", "ledger"), (b"u", "usage")]:
        os.write(fd, key)
        pump(1.0)
        check("%s panel renders without overflow at 40x14" % name, screen.overflow == 0,
              "overflow=%d" % screen.overflow)
        os.write(fd, b"\x1b")
        pump(0.6)

    os.write(fd, b"q")
    deadline = time.monotonic() + 10
    rc = None
    while time.monotonic() < deadline:
        pump(0.2)
        done, status = os.waitpid(pid, os.WNOHANG)
        if done:
            rc = os.WEXITSTATUS(status) if os.WIFEXITED(status) else -1
            break
    check("q exits the client", rc is not None)
    if rc is not None:
        check("exit code 0", rc == 0, "rc=%s" % rc)
    check("alternate screen restored", b"\x1b[?1049l" in bytes(output))
finally:
    try:
        os.kill(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    try:
        os.waitpid(pid, 0)
    except ChildProcessError:
        pass
    try:
        os.close(fd)
    except OSError:
        pass
    shutil.rmtree(directory, ignore_errors=True)

print()
if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print("PASS: narrow-terminal panel degradation, production chain PTY", flush=True)
sys.exit(0)
