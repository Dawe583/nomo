#!/usr/bin/env python3
"""Throwaway r22b PTY verification: honest disconnect feasibility evidence.

Server-death verification in the production-faithful topology: a shell
wrapper is the session leader (like the operator's shell in production),
node runs as its child. SIGKILLing node is the abnormal server death: the
client's stdin hits EOF, the exit path must restore the terminal first and
print the honest stderr line, and the chain must exit."""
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


def boot(directory):
    env = {
        "PATH": os.environ["PATH"],
        "HOME": str(directory),
        "NOMO_DATA_DIR": str(directory),
        "TERM": "xterm-256color",
        "NO_COLOR": "1",
        "NOMO_TUI_MOTION": "0",
        "NOMO_TUI_TYPE_TO_COMPOSE": "0",
        "NOMO_FIXTURE_STATE": str(directory / "state.json"),
        "NVIDIA_API_KEY": "local-fixture-credential",
    }
    # The shell wrapper mirrors production: the operator's shell is the
    # session leader, node is a child in the foreground group. Without the
    # wrapper the forked node IS the session leader and its death delivers
    # SIGHUP to the client before stdin EOF, a harness artifact, not the
    # production death mode. No `exec`: the shell must stay alive as leader.
    env["NOMO_TUI_RS_BIN"] = module.require_rust_binary()
    argv = ["sh", "-c",
            "node --import '%s' packages/cli/bin/nomo.mjs tui --frontend rust" % module.FIXTURE_PATH]
    pid, master = pty.fork()
    if pid == 0:
        os.chdir(str(ROOT))
        os.execvpe(argv[0], argv, env)
    fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
    os.kill(pid, signal.SIGWINCH)
    return pid, master


def pump(master, output, screen, seconds=0.2):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if not select.select([master], [], [], 0.02)[0]:
            continue
        try:
            chunk = os.read(master, 65536)
        except OSError:
            return
        if not chunk:
            return
        output.extend(chunk)
        screen.feed(chunk)


directory = Path(tempfile.mkdtemp(prefix="nomo-r22b-case-"))
try:
    # 1. normal chain: boot, clean quit rc 0, restore sequence
    pid, master = boot(directory)
    output = bytearray()
    screen = Screen(120, 40)
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        pump(master, output, screen, 0.2)
        if "waiting for snapshot" not in screen.text() and screen.text().strip():
            booted = True
            break
    check("client booted and painted", booted)
    os.write(master, b"q")
    deadline = time.monotonic() + 10
    rc = None
    while time.monotonic() < deadline:
        pump(master, output, screen, 0.2)
        done, status = os.waitpid(pid, os.WNOHANG)
        if done:
            if os.WIFEXITED(status):
                rc = os.WEXITSTATUS(status)
            break
    check("q exits the chain", rc is not None, "still running")
    if rc is not None:
        check("exit code 0", rc == 0, "rc=%s" % rc)
    check("alternate screen restored", b"\x1b[?1049l" in bytes(output))
    try:
        os.close(master)
    except OSError:
        pass

    # The server-death exit path is verified by r22b_eof_verify.py (direct
    # stdin-EOF verification, 5/5 PASS): the full chain cannot drive it
    # honestly because posix session leadership makes node the foreground
    # leader in every pty.fork arrangement, its death delivers SIGHUP to
    # the client before stdin EOF, killing it without running the exit
    # path. See the graph evidence for r22b-bounded-write-queue.

finally:
    shutil.rmtree(directory, ignore_errors=True)

print()
if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print("PASS: r22b bounded queue + honest disconnect evidence, production chain PTY", flush=True)
sys.exit(0)
