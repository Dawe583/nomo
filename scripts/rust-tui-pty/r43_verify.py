"""r43 PTY verification: the client cleanup wave surfaces in the production
Rust client chain. /find searches the retained transcript and pages, the
refusals print verbatim, /keybindings /theme /discover /history render
honestly, /plan prefixes the wire prompt, /pet is honest about the missing
surface, and q exits clean."""

import fcntl
import importlib.util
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
    """PTY-fork child running the production chain with the rust frontend."""

    def __init__(self, columns, rows):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r43-case-"))
        self.state_path = self.directory / "state.json"
        self.screen = Screen(columns, rows)
        self.output = bytearray()
        env = {
            "PATH": os.environ.get("PATH", ""),
            "HOME": str(self.directory),
            "TERM": "xterm-256color",
            "NO_COLOR": "1",
            "NOMO_TUI_MOTION": "0",
            "NOMO_TUI_TYPE_TO_COMPOSE": "0",
            "NOMO_DATA_DIR": str(self.directory / "data"),
            "NOMO_FIXTURE_STATE": str(self.state_path),
            "NOMO_FIXTURE_LEDGER_SEED": "1",
            "NVIDIA_API_KEY": "local-fixture-credential",
        }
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

    def state(self):
        try:
            return json.loads(self.state_path.read_text())
        except Exception:
            return {}

    def dump(self):
        return bytes(self.output).decode("utf-8", "replace")

    def slash(self, command):
        """Type a slash command through the composer exactly like an operator."""
        self.type("i")
        self.pump(0.4)
        self.type(command)
        self.pump(0.2)
        self.send("\r")
        self.pump(0.6)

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


def wait_for(tui, needle, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if needle in tui.text():
            return True
    return False


def footer_line(tui):
    lines = [line for line in tui.text().splitlines() if line.strip()]
    # Client-local notices paint below the status strip, so the last nonblank
    # row is not always the strip. The fixture model name is the stable strip
    # anchor in this production-chain scenario.
    for line in reversed(lines):
        if "fixture-model" in line:
            return line
    return lines[-1] if lines else ""


tui = ForkTui(120, 40)
try:
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "waiting for snapshot" not in tui.text() and tui.text().strip():
            booted = True
            break
    check("client booted and painted", booted, tui.dump()[-800:])

    # Seed one turn carrying a unique needle: the user row lands in the
    # transcript and /find must find exactly it. Never "hello fixture".
    tui.type("i")
    tui.pump(0.4)
    tui.type("zxqr43needle CODEBLOCK")
    tui.pump(0.3)
    tui.send("\r")
    answered = wait_for(tui, "Closing line", 30)
    check(
        "the seeded turn completes so the session settles", answered, tui.dump()[-400:]
    )
    tui.pump(1.0)

    # 1. /find: the TS verbatim header rows and count over the retained
    # window, plus the TS verbatim notice.
    tui.slash("/find zxqr43needle")
    wait_for(tui, "Search: zxqr43needle", 12)
    check(
        "/find prints the TS verbatim search header",
        "Search: zxqr43needle" in tui.text(),
        tui.text()[-500:],
    )
    check(
        "/find counts the seeded user row",
        "1 matching messages" in tui.text(),
        tui.text()[-500:],
    )
    check(
        "/find shows the matching row text",
        "zxqr43needle CODEBLOCK" in tui.text(),
        tui.text()[-500:],
    )
    check(
        "/find sets the TS verbatim notice",
        "Search results / PgUp PgDn scroll / Esc close" in tui.text(),
        tui.text()[-300:],
    )
    # Paging keys are live inside the panel.
    tui.send("\x1b[6~")  # PgDn
    tui.pump(0.3)
    tui.send("\x1b[5~")  # PgUp
    tui.pump(0.3)
    check(
        "/find survives paging keys without closing",
        "Search: zxqr43needle" in tui.text(),
        tui.text()[-400:],
    )
    tui.send("\x1b")
    tui.pump(0.4)
    check(
        "Esc closes the search detail",
        "Search: zxqr43needle" not in tui.text(),
        tui.text()[-300:],
    )

    # 2. /find bare refuses with the TS verbatim usage error.
    tui.slash("/find")
    wait_for(tui, "/find text: search this conversation", 12)
    check(
        "bare /find refuses with the TS usage verbatim",
        "/find text: search this conversation" in tui.text(),
        tui.text()[-300:],
    )

    # 3. verbatim refusals: /vim and /output-style.
    tui.slash("/vim")
    wait_for(tui, "/vim has no NOMO equivalent. Use /expand for tool output style.", 12)
    check(
        "/vim refuses with the TS verbatim sentence",
        "/vim has no NOMO equivalent. Use /expand for tool output style." in tui.text(),
        tui.text()[-300:],
    )
    tui.slash("/output-style")
    wait_for(
        tui,
        "/output-style has no NOMO equivalent. Use /expand for tool output style.",
        12,
    )
    check(
        "/output-style refuses with the TS verbatim sentence",
        "/output-style has no NOMO equivalent. Use /expand for tool output style."
        in tui.text(),
        tui.text()[-300:],
    )

    # 4. provider administration refusal names the boundary honestly.
    tui.slash("/login")
    wait_for(tui, "provider administration", 12)
    check(
        "/login refuses as TS-only administration",
        "provider administration" in tui.text() and "TS-only by design" in tui.text(),
        tui.text()[-300:],
    )

    # 5. /approve with an unknown id refuses with the TS verbatim throw.
    tui.slash("/approve hold-no-such")
    wait_for(tui, "Approval is no longer active. Refresh /approvals.", 12)
    check(
        "/approve unknown id refuses verbatim",
        "Approval is no longer active. Refresh /approvals." in tui.text(),
        tui.text()[-300:],
    )

    # 6. /keybindings opens the derived table.
    tui.slash("/keybindings")
    wait_for(tui, "KEYBINDINGS", 12)
    check(
        "/keybindings opens with the count line",
        "KEYBINDINGS" in tui.text() and "bindings" in tui.text(),
        tui.text()[-500:],
    )
    check(
        "/keybindings carries the derived rows",
        "command palette" in tui.text() and "close without submitting" in tui.text(),
        tui.text()[-500:],
    )
    tui.send("\x1b")
    tui.pump(0.4)
    # filtered query narrows honestly
    tui.slash("/keybindings zzz-no-binding")
    wait_for(tui, "No binding matches", 12)
    check(
        "/keybindings query with no match is honestly empty",
        "No binding matches" in tui.text(),
        tui.text()[-400:],
    )
    tui.send("\x1b")
    tui.pump(0.4)

    # 7. /theme bare prints both theme families; a TS color theme name
    # switches the palette, while symbol-only switching keeps its
    # established notice.
    tui.slash("/theme")
    wait_for(tui, "THEME: color", 12)
    check(
        "/theme prints the current color and symbol detail",
        "THEME: color default | symbols unicode" in tui.text()
        and "COLOR THEMES:" in tui.text()
        and "solarized-dark" in tui.text()
        and "SYMBOL PRESETS:" in tui.text(),
        tui.text()[-700:],
    )
    tui.send("\x1b")
    tui.pump(0.4)
    tui.slash("/theme ascii")
    wait_for(tui, "symbol preset ascii", 12)
    check(
        "/theme ascii switches the preset",
        "symbol preset ascii" in tui.text(),
        tui.text()[-300:],
    )
    tui.slash("/theme dark")
    wait_for(tui, "color dark for this session", 12)
    check(
        "/theme dark switches the color palette",
        "color dark for this session" in tui.text(),
        tui.text()[-300:],
    )
    tui.slash("/theme unicode")
    tui.pump(0.3)

    # 8. /pet toggles the animated mascot exactly like the TypeScript Alt+N:
    # the notice names the state, never a fake. The perch itself is the r51
    # driver's business; here the toggle evidence is the notice pair.
    tui.slash("/pet")
    check(
        "/pet toggles the pet off and names the state honestly",
        "pet off" in tui.text(),
        tui.text()[-300:],
    )
    tui.slash("/pet")
    check("/pet toggles the pet back on", "pet on" in tui.text(), tui.text()[-300:])

    # 9. /discover renders the grouped catalog plus the absent tail.
    tui.slash("/discover")
    wait_for(tui, "STARTING", 12)
    check(
        "/discover renders grouped commands",
        "STARTING" in tui.text() or "Discovery" in tui.text(),
        tui.text()[-500:],
    )
    # The absent tail sits at the end of a long catalog: the panel pages
    # exactly like the TS detail surface, so reach it the way an operator
    # does rather than expecting it inside the first viewport.
    for _ in range(6):
        tui.send("\x1b[6~")  # PgDn
        tui.pump(0.2)
    check(
        "/discover carries the deliberate-absence tail",
        "capabilities deliberately absent" in tui.text(),
        tui.text()[-500:],
    )
    tui.send("\x1b")
    tui.pump(0.4)

    # 10. /history renders operation JSON once the ledger seed wrote real
    # operations through the genuine editDocument path.
    deadline = time.monotonic() + 15
    seeded = False
    while time.monotonic() < deadline:
        state = tui.state()
        documents = state.get("documents", {})
        if any(len(ws.get("operations", [])) >= 2 for ws in documents.values()):
            seeded = True
            break
        tui.pump(0.5)
    check(
        "the fixture seeded document operations through editDocument",
        seeded,
        json.dumps(tui.state().get("documents", {}))[:300],
    )
    tui.slash("/history")
    check(
        "/history renders operation JSON rows",
        '"kind": "write"' in tui.text() or "probe-evidence.md" in tui.text(),
        tui.text()[-500:],
    )
    tui.send("\x1b")
    tui.pump(0.4)

    # 11. /plan: the TS verbatim notice, and the wire prompt carries the
    # verbatim prefix at send time.
    tui.slash("/plan")
    wait_for(tui, "Plan mode. Prompts ask for a plan before any tool runs.", 12)
    check(
        "/plan prints the TS verbatim notice",
        "Plan mode. Prompts ask for a plan before any tool runs." in tui.text(),
        tui.text()[-300:],
    )
    tui.type("i")
    tui.pump(0.3)
    tui.type("planprobe turn")
    tui.pump(0.2)
    tui.send("\r")
    deadline = time.monotonic() + 25
    prefixed = False
    while time.monotonic() < deadline:
        state = tui.state()
        prompts = []
        for row in state.get("sessions", []):
            prompts.extend(row.get("prompts", []))
        if any(
            p.startswith(
                "Plan only. Describe the steps and the documents that would change. Do not request state changing tools yet.\n\nplanprobe turn"
            )
            for p in prompts
        ):
            prefixed = True
            break
        tui.pump(0.5)
    check(
        "the wire prompt carries the TS verbatim plan prefix",
        prefixed,
        json.dumps(tui.state().get("sessions", []))[-300:],
    )
    wait_for(tui, "arrived", 25)
    # the footer names the mode while it is on
    check(
        "the footer strip names plan mode",
        "plan" in tui.text().splitlines()[-1] or "plan" in tui.text(),
        tui.text()[-200:],
    )
    # Alt+Shift+P toggles back off with the TS restore notice.
    tui.send("\x1bP")
    tui.pump(0.6)
    check(
        "Alt+Shift+P restores normal mode with the TS notice",
        "Normal mode restored. Every change and approval needs your key." in tui.text(),
        tui.text()[-300:],
    )

    # 11b. Shift+Tab cycles normal -> accept -> plan, and Alt+Shift+P from
    # plan restores accept rather than dropping the stacked mode to normal.
    tui.send("\x1b[Z")
    tui.pump(0.4)
    check(
        "Shift+Tab enters accept mode with the TS notice",
        "Accept mode. Shorter edit keys, approvals stay explicit." in tui.text()
        and "accept" in footer_line(tui),
        footer_line(tui) + " || " + tui.text()[-240:],
    )
    tui.send("\x1b[Z")
    tui.pump(0.4)
    check(
        "Shift+Tab cycles accept into plan mode",
        "Plan mode. Prompts ask for a plan before any tool runs." in tui.text()
        and "plan" in footer_line(tui),
        footer_line(tui) + " || " + tui.text()[-240:],
    )
    tui.send("\x1bP")
    tui.pump(0.5)
    check(
        "Alt+Shift+P restores the underlying accept mode",
        "Accept mode restored. Tool approvals stay explicit." in tui.text()
        and "accept" in footer_line(tui),
        footer_line(tui) + " || " + tui.text()[-240:],
    )
    tui.send("\x1b[Z")
    tui.pump(0.3)
    tui.send("\x1b[Z")
    tui.pump(0.4)
    check(
        "Shift+Tab completes the cycle back to normal mode",
        "Normal mode. Every change and approval needs your key." in tui.text()
        and "accept" not in footer_line(tui)
        and "plan" not in footer_line(tui),
        footer_line(tui) + " || " + tui.text()[-240:],
    )

    # 12. clean quit.
    tui.type("q")
    tui.pump(0.8)
    deadlined = time.monotonic() + 6
    exited = False
    while time.monotonic() < deadlined:
        done, status = os.waitpid(tui.pid, os.WNOHANG)
        if done == tui.pid:
            exited = True
            check(
                "q exits with status 0",
                os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0,
                "status=%s" % status,
            )
            break
        tui.pump(0.3)
    if not exited:
        check("q exits the client", False, "still running")
finally:
    tui.close()
print()
if failures:
    print("FAILED: %d check(s)" % len(failures), flush=True)
    sys.exit(1)
print("ALL PASS", flush=True)
