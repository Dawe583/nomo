#!/usr/bin/env python3
"""Smoke an installed TUI through its bin launcher in a real PTY.

The verifier intentionally uses the `.bin` launcher rather than the JavaScript
target: a tarball is not packaged for a consumer until the executable npm
installs can start the interactive program and restore the terminal on exit.

Plain `nomo tui` is the Rust frontend since the 2026-12-03 flip. A packaged
tarball with no Rust payload is JS-only: pass `--js-only` to explicitly run the
TypeScript frontend and never treat that pass as a native receipt.
"""

import fcntl
import os
from pathlib import Path
import pty
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import time

USAGE = (
    "usage: python3 scripts/src/verify-installed-tui.py "
    "[--js-only] <installed-nomo-launcher>"
)


def read_available(master, output, timeout):
    """Append PTY output until timeout; return True while the PTY is readable."""
    if not select.select([master], [], [], timeout)[0]:
        return False
    try:
        chunk = os.read(master, 65536)
    except OSError:
        return False
    if not chunk:
        return False
    output.extend(chunk)
    return True


def main(argv):
    args = argv[1:]
    js_only = False
    if args and args[0] == "--js-only":
        js_only = True
        args = args[1:]
    if len(args) != 1 or args[0].startswith("-"):
        print(USAGE, file=sys.stderr)
        return 2
    launcher = Path(args[0]).resolve()
    if not launcher.exists():
        print(f"installed launcher does not exist: {launcher}", file=sys.stderr)
        return 2

    directory = Path(tempfile.mkdtemp(prefix="nomo-installed-tui-"))
    master, slave = pty.openpty()
    original = termios.tcgetattr(slave)
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    environment = {
        "PATH": os.environ["PATH"],
        "HOME": str(directory),
        "NOMO_DATA_DIR": str(directory),
        "TERM": "xterm-256color",
        "NO_COLOR": "1",
        "NOMO_TUI_MOTION": "0",
    }
    command = [str(launcher), "tui"]
    if js_only:
        command.extend(["--frontend", "ts"])
    process = subprocess.Popen(
        command,
        cwd=directory,
        env=environment,
        stdin=slave,
        stdout=slave,
        stderr=slave,
        start_new_session=True,
    )
    output = bytearray()
    try:
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline and (
            b"\x1b[?2004h" not in output
            or b"NOMO" not in output
            or b"Draft" not in output
        ):
            read_available(master, output, 0.1)
        assert b"\x1b[?2004h" in output, "installed TUI never entered interactive mode"
        assert b"NOMO" in output, "installed TUI did not render the NOMO header"
        assert b"Draft" in output, "installed TUI did not render the composer"

        os.write(master, b"\x04")
        deadline = time.monotonic() + 2
        while (
            time.monotonic() < deadline
            and process.poll() is None
            and b"Press Ctrl+D again to exit." not in output
        ):
            read_available(master, output, 0.05)
        assert process.poll() is None, "one Ctrl+D exited the installed TUI"
        assert b"Press Ctrl+D again to exit." in output, (
            "first Ctrl+D did not show the exit confirmation"
        )
        os.write(master, b"\x04")
        deadline = time.monotonic() + 15
        while process.poll() is None and time.monotonic() < deadline:
            read_available(master, output, 0.1)
        assert process.poll() == 0, (
            "double Ctrl+D did not exit the installed TUI cleanly"
        )
        process.wait(timeout=1)
        while select.select([master], [], [], 0)[0]:
            if not read_available(master, output, 0):
                break
        if js_only:
            assert b"NOMO: stopping" in output, (
                "TypeScript frontend stopping message was not emitted"
            )
        assert b"\x1b[?1049l" in output, "alternate screen was not restored"
        assert b"\x1b[?2004l" in output, "bracketed paste was not restored"
        restored = termios.tcgetattr(master)
        restored[3] &= ~getattr(termios, "PENDIN", 0)
        original[3] &= ~getattr(termios, "PENDIN", 0)
        assert restored == original, "termios was not restored"
        label = (
            "installed JS-only launcher renders the TypeScript TUI"
            if js_only
            else "installed launcher renders the TUI"
        )
        print(f"PASS: {label} and restores the terminal", flush=True)
        return 0
    except AssertionError as error:
        print(f"FAIL: {error}", file=sys.stderr)
        return 1
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        os.close(master)
        os.close(slave)
        shutil.rmtree(directory, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
