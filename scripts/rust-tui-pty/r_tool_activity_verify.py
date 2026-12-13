#!/usr/bin/env python3
"""Replay synthetic public Workbench tool events on the native PTY.

This is the Rust display boundary, not a provider, tool or CLI integration.
Only NDJSON goes to stdin. Ctrl+O, Ctrl+Shift+O and quit use the terminal.
The two canaries are inert strings, never credentials or executed commands.
"""
import errno
import fcntl
import json
import os
import pty
import re
import select
import shutil
import signal
import struct
import tempfile
import termios
import time

from base import SCRATCH, Screen
from rust_binary import require_rust_binary


def messages(refresh=False, brief=False):
    session = dict(id="sample", workspace="fixture", model="demo", status="running",
                   continuationCount=0, runTokenCount=0)
    snapshot = dict(version=1, session=session, sessions=[session], approvals=[],
                    provider=dict(status="ready"), palette=[], diagnostics=[])
    yield dict(type="snapshot", snapshot=snapshot)

    def tool(seq, text, **fields):
        kind = "tool.started" if "arguments" in fields else "tool.result"
        payload = dict(tool="bash", callId=f"demo-{(seq + 1) // 2}", **fields)
        return dict(type="transcript.appended", sessionId=session["id"], event=dict(
            seq=seq, kind="tool", type=kind, at=f"2026-01-01T00:00:0{seq}.000Z",
            text=text, payload=payload))

    start = tool(1, "Requested bash.", arguments={"command": "check token=INK99"})
    yield start
    result = tool(2, "bash: result received", result={
        "exit_code": 0, "content": [{"type": "text", "text": "built secret=VIOLET9\nfn sample() {}"}]})
    if refresh:
        # The transport may replace a page instead of appending the result.
        page = dict(sessionId=session["id"], events=[start["event"], result["event"]],
                    latestSeq=2, oldestSeq=1, hasMore=False, nextBeforeSeq=None)
        yield dict(type="snapshot", snapshot=dict(snapshot, transcript=page))
    else:
        yield result
    for seq, outcome in (
        (3, "Tool request denied by Workbench policy."),
        (5, "Tool outcome unknown. Inspect the ledger before retrying."),
    ):
        if brief:
            break
        yield tool(seq, "Requested bash.", arguments={
            "preview": "Input withheld by Workbench safety limits."})
        yield tool(seq + 1, outcome, result={
            "isError": True, "content": [{"type": "text", "text": outcome}]})
    yield dict(type="session.updated", session=dict(session, status="idle"))

    # A full retained window with older history available. Folding the
    # cards must not look like the user asking for another page.
    history = [dict(start["event"], seq=n, payload=dict(start["event"]["payload"],
                    callId=f"history-{n}")) for n in range(10, 25)]
    page = dict(sessionId=session["id"], events=history, latestSeq=24,
                oldestSeq=10, hasMore=True, nextBeforeSeq=10)
    yield dict(type="snapshot", snapshot=dict(snapshot, transcript=page))


def replay(binary, cols, rows, home, intents):
    mono = cols < 120
    env = dict(HOME=home, NOMO_DATA_DIR=home, TERM="xterm-256color",
               LANG="C.UTF-8", NOMO_TUI_MOTION="0")
    if mono:
        env.update(NO_COLOR="1", NOMO_TUI_SYMBOLS="ascii")
    reader, writer = os.pipe()
    pid, tty = pty.fork()
    if pid == 0:
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        os.dup2(reader, 0)
        os.dup2(intents.fileno(), 1)
        os.chdir(home)
        os.execve(binary, [binary], env)
    os.close(reader)
    screen, raw = Screen(cols, rows), bytearray()
    errors = []

    def expect(*markers):
        deadline = time.monotonic() + 6
        while time.monotonic() < deadline:
            if not select.select([tty], [], [], 0.1)[0]:
                continue
            try:
                chunk = os.read(tty, 65536)
            except OSError as exc:
                if exc.errno == errno.EIO:
                    break
                raise
            if not chunk:
                break
            raw.extend(chunk)
            screen.feed(chunk)
            if screen.overflow:
                raise AssertionError(f"{cols}x{rows}: terminal overflow")
            text = screen.text()
            if not markers:
                continue  # Drain through EOF to verify terminal restoration.
            if all(word in text for word in markers):
                return text
        if markers:
            raise AssertionError(f"{cols}x{rows}: missing {markers!r}")

    events = iter(messages(refresh=cols == 80, brief=cols < 80))

    def send():
        event = next(events)
        os.write(writer, (json.dumps(dict(version=1, event=event)) + "\n").encode())
        return event

    def toggle(mode):
        os.write(tty, b"\x0f")
        return expect(f"Agent activity: {mode}.")

    def check(mode, text, *markers):
        for marker in markers:
            if marker not in text:
                errors.append(f"{mode}: missing {marker!r}")

    try:
        send()
        send()
        expect("requested", "check token=[redacted]")
        send()
        detail = expect("exit code: 0", "1.0s elapsed")
        # A notice alone is not a toggle. Both CSI-u spellings must change
        # the painted cards, while no tool or run intent leaves the client.
        os.write(tty, b"\x1b[111;6u")
        folded = expect("Tool activity hidden", "Ctrl+Shift+O show", "No messages in view")
        for marker in ("check token=", "built", "fn sample()", "exit code:", "Shell"):
            if marker in folded:
                errors.append(f"hidden: stale card content {marker!r}")
        os.write(tty, b"\x1b[79;6u")
        expect("Tool activity visible", "exit code: 0", "1.0s elapsed")
        expanded = toggle("expanded")
        compact = toggle("compact")
        check("compact", compact, "Completed", "built", "secret=[redacted]")
        if cols >= 80:
            for mode, text in (("details", detail), ("expanded", expanded)):
                check(mode, text, "completed", "built secret=[redacted]", "fn sample() {}")
                if text.count("check token=[redacted]") != 2:
                    errors.append(f"{mode}: expected both masked copies of the command")
            check("compact", compact, "Requested", "check token=[redacted]")
            toggle("details")
            for _ in range(2):
                send()
                reason = send()["event"]["text"]
                text = expect(reason)
                heading = text.split(reason)[0].rsplit("bash", 1)[-1]
                check("refused or unknown", heading, "failed")
        send()
        expect("idle")
        if cols < 80:
            toggle("details")
        send()
        expect("requested", "check token=[redacted]")
        os.write(tty, b"\x1b[111;6u")
        expect("Tools hidden", "No messages in view")
        os.write(tty, b"q")
        expect()
        if b"\x1b[?1049l" not in raw or os.fstat(intents.fileno()).st_size:
            errors.append("missing terminal restore or unexpected outbound intent")
        for field, canary in (("command", b"INK99"), ("output", b"VIOLET9")):
            if canary in raw:
                errors.append(f"unmasked {field} canary on PTY")
        if mono and re.search(rb"\x1b\[[0-9;]*(?:38|48);[25];", raw):
            errors.append("extended color despite NO_COLOR")
    finally:
        os.close(writer)
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            done, status = os.waitpid(pid, os.WNOHANG)
            if done:
                break
            time.sleep(0.01)
        else:
            os.kill(pid, signal.SIGKILL)
            _, status = os.waitpid(pid, 0)
        os.close(tty)
    if status:
        errors.append(f"Native client exited with status {status}")
    if errors:
        raise AssertionError(f"{cols}x{rows}: " + "; ".join(errors))
    print(f"PASS {cols}x{rows}: tool activity, masking, fold/reveal, local mode cycle and quit")


if __name__ == "__main__":
    failures = []
    try:
        for cols, rows in ((120, 40), (80, 40), (40, 12)):
            with tempfile.TemporaryDirectory() as home, tempfile.TemporaryFile() as intents:
                try:
                    replay(require_rust_binary(), cols, rows, home, intents)
                except AssertionError as error:
                    failures.append(str(error))
        if failures:
            raise SystemExit("\n".join(failures))
    finally:
        shutil.rmtree(SCRATCH)
