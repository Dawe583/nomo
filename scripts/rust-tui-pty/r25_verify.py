#!/usr/bin/env python3
"""r25 PTY verification: export over the wire in the
production Rust client chain.

pty.fork() gives the chain a controlling terminal - subprocess start_new_session
does not, and the Rust client's /dev/tty setup fails in a forked child without
one. The production frontend wire is exercised end to end: fixture workbench,
loopback provider, rust frontend, nomo-tui binary, real terminal emulation.

Checks: no frame overflow; client booted and painted; the seeded writes appear over the wire before export; the ledger export notice carries a path; the ledger export file exists with entries; the export file is 0600; the ledger export file exists; the chat export notice carries a path; the chat export file parses; the documents panel opens; the document export notice carries a path; the document export file exists; q exits the client; exit code 0; q rc 0, restore sequence.
"""
import fcntl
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
spec = importlib.util.spec_from_file_location("nomo_r18_base", BASE)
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

    def __init__(self, columns, rows):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r25-case-"))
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
            # Seeds two workspace writes through the real editDocument path so
            # the undo target exists with genuine signed evidence.
            "NOMO_FIXTURE_LEDGER_SEED": "1",
            # The export dir must be isolated: the child cwd is the repo
            # root, so the default ./nomo-exports would write into the real
            # repository. The server resolves its own env, exactly as the
            # TS surface does.
            "NOMO_EXPORT_DIR": str(self.directory / "exports"),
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

    def state(self):
        try:
            return json.loads(self.state_path.read_text())
        except Exception:
            return {}

    def operations(self):
        """Workspace operation truth as the workbench itself holds it."""
        snapshot = self.state()
        documents = snapshot.get("documents") or {}
        for entry in documents.values():
            return entry.get("operations") or []
        return []

    def wait_operations(self, count, timeout=25):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            operations = self.operations()
            if len(operations) >= count:
                return operations
            self.pump(0.15)
        return self.operations()

    def poll(self):
        done, status = os.waitpid(self.pid, os.WNOHANG)
        if not done:
            return None
        if os.WIFEXITED(status):
            return os.WEXITSTATUS(status)
        return -1

    def dump(self):
        return "\n".join("%2d|%s" % (i, l) for i, l in enumerate(self.screen.lines()))

    def assert_frame_fits(self):
        if self.screen.overflow:
            check("no frame overflow", False, "%d overflows" % self.screen.overflow)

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
        shutil.rmtree(self.directory, ignore_errors=True)


tui = ForkTui(180, 40)
rc = 0
try:
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "waiting for snapshot" not in tui.text() and tui.text().strip():
            booted = True
            break
    check("client booted and painted", booted, tui.dump()[-800:])

    # Start a session, the fixture seeds ledger writes on session creation.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello terminal")
    tui.send("\r")
    deadline = time.monotonic() + 40
    while time.monotonic() < deadline:
        tui.pump(0.3)
        text = tui.text()
        if "Streamed" in text or "sess-" in text:
            break
    tui.pump(2.0)

    export_dir = tui.directory / "exports"

    # Seeding is asynchronous, the fixture writes through real editDocument
    # once the session goes idle. An export before the seed lands would be an
    # honestly empty chain, which is correct behavior but not the wave's
    # proof. The documents panel surfaces the seeded operations over the
    # wire, so their appearance IS the gate.
    tui.type("D")
    deadline = time.monotonic() + 20
    seeded = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        if "probe-evidence.md" in tui.text():
            seeded = True
            break
    tui.send("\x1b")
    tui.pump(0.5)
    check("the seeded writes appear over the wire before export", seeded, tui.text()[-400:])

    # --- /export ledger (bare /export defaults to ledger, TS parity) ------
    tui.type("i")
    tui.pump(0.4)
    tui.type("/export")
    tui.send("\r")
    deadline = time.monotonic() + 15
    ledger_path = None
    while time.monotonic() < deadline:
        tui.pump(0.4)
        text = tui.text()
        if "Export:" in text and "ledger-" in text:
            # The host path is long enough to wrap off a 120-column screen:
            # the .jsonl suffix is often invisible, so match the filename
            # stem and read the path by scanning the export dir instead.
            ledger_path = True
            break
    check("the ledger export notice carries a path", bool(ledger_path), tui.text()[-500:])
    if ledger_path:
        import glob as globlib
        ledger_files = sorted(globlib.glob(str(export_dir / "ledger-*.jsonl")))
        check(
            "the export lands inside the isolated dir, never the repo",
            len(ledger_files) >= 1,
            str(list(export_dir.glob("*")) if export_dir.exists() else "no dir"),
        )
        ledger_path = ledger_files[0] if ledger_files else None
        import json as jsonlib
        try:
            content = open(ledger_path).read()
            lines = [line for line in content.strip().split("\n") if line.strip()]
            check("the ledger export file exists with entries", len(lines) >= 1, "%d lines" % len(lines))
            first = jsonlib.loads(lines[0])
            check(
                "exported lines are real chain records",
                "hash" in first or "seq" in first,
                sorted(first.keys())[:6],
            )
            import re as relib
            match = relib.search(r"(\d+) bytes", tui.text())
            check(
                "the byte count in the notice is honest",
                match is not None and int(match.group(1)) == len(content.encode("utf-8")),
                (match.group(1) if match else "no count visible") + " vs file %d" % len(content.encode("utf-8")),
            )
            import os as oslib, stat as statlib
            mode = statlib.S_IMODE(oslib.stat(ledger_path).st_mode)
            check("the export file is 0600", mode == 0o600, oct(mode))
        except FileNotFoundError:
            check("the ledger export file exists", False, ledger_path)

    # --- /export chat -------------------------------------------------------
    tui.type("i")
    tui.pump(0.4)
    tui.type("/export chat")
    tui.send("\r")
    deadline = time.monotonic() + 15
    chat_path = None
    while time.monotonic() < deadline:
        tui.pump(0.4)
        text = tui.text()
        if "Export:" in text and "chat-" in text:
            import glob as globlib
            matches = sorted(globlib.glob(str(export_dir / "chat-*.json")))
            if matches:
                chat_path = matches[0]
                break
    check("the chat export notice carries a path", bool(chat_path), tui.text()[-500:])
    if chat_path:
        import json as jsonlib
        try:
            view = jsonlib.loads(open(chat_path).read())
            check(
                "the chat export is the serialized session view",
                "events" in view and isinstance(view["events"], list),
                sorted(view.keys())[:8],
            )
        except (FileNotFoundError, ValueError) as error:
            check("the chat export file parses", False, str(error))

    # --- document export through the panel ----------------------------------
    # The seeded writes exist as operations: open D, x exports the selected
    # row's document (newest by default).
    tui.type("D")
    tui.pump(1.2)
    text = tui.text()
    check("the documents panel opens", "DOCUMENTS" in text, text[-500:])
    tui.type("x")
    deadline = time.monotonic() + 15
    doc_path = None
    while time.monotonic() < deadline:
        tui.pump(0.4)
        text = tui.text()
        if "Export:" in text and "document-" in text:
            import glob as globlib
            matches = sorted(globlib.glob(str(export_dir / "document-*.txt")))
            if matches:
                doc_path = matches[0]
                break
    check("the document export notice carries a path", bool(doc_path), tui.text()[-500:])
    if doc_path:
        try:
            body = open(doc_path).read()
            check(
                "the document export carries real seeded content",
                "seeded ledger write" in body,
                body[:120],
            )
        except FileNotFoundError:
            check("the document export file exists", False, doc_path)
    tui.send("\x1b")
    tui.pump(0.5)

    # --- /export document without any selection: honest notice --------------
    # Selection was made above, so this path is unreachable in one session ,
    # the honest check is the export-document form existing at all; the no-
    # selection path is covered client-side in crate tests. Verify instead
    # that a repeated export with a fresh key succeeds (no false in-flight).
    tui.type("i")
    tui.pump(0.4)
    tui.type("/export ledger")
    tui.send("\r")
    deadline = time.monotonic() + 15
    second = False
    while time.monotonic() < deadline:
        tui.pump(0.4)
        text = tui.text()
        count = sum(1 for line in text.splitlines() if "Export:" in line)
        if count >= 1 and "already in flight" not in text:
            # the second export produces its own file, compare directory
            import glob as globlib
            exports = globlib.glob(str(export_dir / "ledger-*.jsonl"))
            if len(exports) >= 2:
                second = True
                break
    check(
        "a fresh export key writes its own file, exactly-once is per key",
        second,
        str(list((export_dir).glob("*")) if export_dir.exists() else "no dir"),
    )

    tui.assert_frame_fits()

    # clean quit
    tui.type("q")
    deadline = time.monotonic() + 10
    exit_rc = None
    while time.monotonic() < deadline:
        polled = tui.poll()
        if polled is not None:
            exit_rc = polled
            break
        tui.pump(0.2)
    check("q exits the client", exit_rc is not None, "still running" if exit_rc is None else "")
    if exit_rc is not None:
        check("exit code 0", exit_rc == 0, "rc=%s" % exit_rc)
        check(
            "alternate screen restored",
            b"\x1b[?1049l" in bytes(tui.output),
            "restore sequence missing",
        )
finally:
    tui.close()

if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print("PASS: r25 export over the wire, production chain PTY", flush=True)
sys.exit(0)
