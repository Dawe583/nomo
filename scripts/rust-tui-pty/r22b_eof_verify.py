#!/usr/bin/env python3
"""Direct EOF verification of the honest disconnect path: spawn nomo-tui
under a PTY with stdin at EOF (exactly what a dead server's closed pipe
delivers); assert restore precedes the stderr message, exit code 0."""
import fcntl
from pathlib import Path
import os
import pty
import signal
import sys
import time

binary = str(Path(__file__).resolve().parents[2] / "packages/tui-rs/target/debug/nomo-tui")
failures = []

def check(label, condition, detail=""):
    if condition:
        print("PASS: %s" % label, flush=True)
    else:
        failures.append(label)
        print("FAIL: %s %s" % (label, detail), flush=True)

pid, m = pty.fork()
if pid == 0:
    devnull = os.open("/dev/null", os.O_RDONLY)
    os.dup2(devnull, 0)  # stdin EOF immediately — the dead server's pipe state
    r, w = os.pipe()
    os.dup2(w, 1)
    os.close(r)
    os.execvpe(binary, [binary], {"PATH": os.environ["PATH"], "TERM": "xterm-256color", "NO_COLOR": "1"})

fcntl.fcntl(m, fcntl.F_SETFL, os.O_NONBLOCK)
data = b""
deadline = time.monotonic() + 8
status = None
while time.monotonic() < deadline:
    try:
        chunk = os.read(m, 65536)
        if chunk:
            data += chunk
    except OSError:
        pass
    done, st = os.waitpid(pid, os.WNOHANG)
    if done:
        status = st
        break
    time.sleep(0.1)
time.sleep(0.3)
try:
    while True:
        chunk = os.read(m, 65536)
        if not chunk:
            break
        data += chunk
except OSError:
    pass

try:
    if status is None:
        check("client exits on stdin EOF", False, "still running")
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
    else:
        check("client exits on stdin EOF", True)
        code = os.WEXITSTATUS(status) if os.WIFEXITED(status) else -1
        check("exit code 0 (server close is not a client failure)", code == 0, "rc=%s" % code)
finally:
    pass

check("stderr message names the server close",
      b"server closed the connection" in data, "tail=%r" % data[-200:])
check("alternate screen restored", b"\x1b[?1049l" in data)
if b"\x1b[?1049l" in data and b"server closed the connection" in data:
    check("restore precedes the message",
          data.index(b"\x1b[?1049l") < data.index(b"server closed the connection"))
os.close(m)

print()
if failures:
    print("FAILED: %d checks" % len(failures), flush=True)
    sys.exit(1)
print("PASS: r22b honest disconnect, direct EOF verification", flush=True)
sys.exit(0)
