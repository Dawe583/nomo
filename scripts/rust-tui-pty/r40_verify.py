#!/usr/bin/env python3
"""r40 PTY verification: the /share export variant in the production Rust
client chain.

The operator's prompt carries a fake secret shape (api_key=...) that the
redaction pipeline must consume. /share first reads the full transcript
(paging assembly), then shows the PREVIEW REDACTED SESSION SHARE overlay
with redacted content and no secret bytes. n cancels with nothing written.
A second /share confirmed with y applies through the digest-confirmed
export: the file lands in NOMO_EXPORT_DIR with the session-share-<ts>-
<uuid8>.json naming shape, the notice reports the path, the written bytes
carry the redacted document and never the secret. q exits clean.
"""
import fcntl
import importlib.util
import json
import os
import pty
import re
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
spec = importlib.util.spec_from_file_location("nomo_r40_base", BASE)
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
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r40-case-"))
        self.export_dir = self.directory / "exports"
        self.export_dir.mkdir()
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
            "NVIDIA_API_KEY": "local-fixture-credential",
            # The export lands in the probe-visible directory through the
            # server's own env resolution, exactly the production path.
            "NOMO_EXPORT_DIR": str(self.export_dir),
            # 95 fast seeded turns plus the operator turn generate well
            # over 500 raw transcript events, so /share must chain at
            # least two 500-row transcript.page responses before building.
            "NOMO_FIXTURE_TRANSCRIPT_SEED": "95",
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

    def poll(self):
        done, status = os.waitpid(self.pid, os.WNOHANG)
        if not done:
            return None
        if os.WIFEXITED(status):
            return os.WEXITSTATUS(status)
        return -1

    def dump(self):
        return "\n".join("%2d|%s" % (i, l) for i, l in enumerate(self.screen.lines()))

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


def wait_for(tui, predicate, seconds, what):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        tui.pump(0.3)
        if predicate():
            return True
    print("TIMEOUT waiting for %s; tail=%s" % (what, tui.dump()[-1000:]), flush=True)
    return False


tui = ForkTui(150, 44)
try:
    deadline = time.monotonic() + 25
    booted = False
    while time.monotonic() < deadline:
        tui.pump(0.2)
        if "waiting for snapshot" not in tui.text() and tui.text().strip():
            booted = True
            break
    check("client booted and painted", booted, tui.dump()[-800:])
    early_rc = tui.poll()
    if early_rc is not None:
        raw = bytes(tui.output).decode("utf-8", "replace")
        check("production chain stays alive after boot", False,
              "rc=%s output=%s" % (early_rc, raw[-700:]))
        print()
        print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
        sys.exit(1)
    check("production chain stays alive after boot", True)

    # One prompt carrying the fake secret shape the pipeline must redact.
    tui.type("i")
    tui.pump(0.4)
    tui.type("hello share review api_key=fixture-secret-123")
    tui.pump(0.3)
    tui.send("\r")

    # Wait until the genuine fixture seeding has driven the transcript
    # across one wire page boundary and every seeded run has gone idle.
    deadline = time.monotonic() + 55
    seeded_count = 0
    while time.monotonic() < deadline:
        sessions = tui.state().get("sessions") or []
        if sessions:
            seeded_count = sessions[0].get("events") or 0
            if seeded_count > 500 and all(row.get("status") != "running" for row in sessions):
                break
        tui.pump(0.4)
    tui.pump(0.5)
    state = tui.state()
    prompts = (state.get("sessions") or [{}])[0].get("prompts") or []
    check("the fixture prompt landed in the transcript",
          any("api_key=fixture-secret-123" in prompt for prompt in prompts),
          "prompts=%s" % str(prompts)[:300])
    check("the seeded transcript crosses the 500-row wire page size",
          seeded_count > 500, "events=%s" % seeded_count)

    # --- /share pages the transcript then shows the preview overlay --------
    tui.type("i")
    tui.pump(0.3)
    tui.command("/share")
    opened = wait_for(
        tui,
        lambda: "PREVIEW REDACTED SESSION SHARE" in tui.text(),
        20, "the share preview opening",
    )
    check("/share opens the preview overlay with the TS title", opened,
          tui.dump()[-1200:])
    count_match = re.search(r"Events: ([0-9]+)", tui.text())
    preview_count = int(count_match.group(1)) if count_match else 0
    check("the preview event count proves transcript paging beyond the initial 100-row snapshot",
          preview_count > 100, "count=%s screen=%s" % (preview_count, tui.dump()[-800:]))
    text = tui.text()
    # The overlay rows are the contiguous run under the export-preview top
    # border down to its bottom border; the transcript rail rides further
    # right, so the interior is the segment between the first two border
    # glyphs exactly, never everything before the last one.
    all_rows = tui.screen.lines()
    top = next((i for i, row in enumerate(all_rows) if "export preview" in row), 0)
    overlay_rows = []
    for row in all_rows[top + 1:]:
        if "\u2570" in row and "\u2500" in row:
            break
        overlay_rows.append(row)
    overlay_text = "\n".join(overlay_rows)
    # wrap_cells breaks rows at the fixed cell width, even inside a word;
    # stripping the panel chrome and concatenating rows reconstructs the copy.
    parts = []
    for row in overlay_rows:
        segments = row.split("\u2502")
        if len(segments) >= 3:
            # Never rstrip: the wrap point can carry the word-separating
            # space at either row edge, and stripping it glues the words.
            parts.append(segments[1][1:])
    reconstructed = re.sub(r"\s+", "", "".join(parts))
    check("the exclusion sentence rides verbatim",
          re.sub(r"\s+", "", "Includes timestamps, roles and redacted text; excludes IDs, provider settings, tool payloads, usage and decision tokens.") in reconstructed,
          reconstructed)
    check("the destination line rides",
          re.sub(r"\s+", "", "Destination: local file only") in reconstructed, reconstructed)
    check("the network honesty line rides verbatim",
          re.sub(r"\s+", "", "No network request is made.") in reconstructed, reconstructed)
    check("the retained-window honesty line appears for the paged transcript",
          re.sub(r"\s+", "", "Preview covers the retained transcript window; anything already trimmed never rides.") in reconstructed,
          reconstructed)
    check("the redacted secret shape appears in the preview",
          "api_key=[redacted]" in reconstructed, reconstructed)
    secret_row = next((i for i, row in enumerate(overlay_rows) if "fixture-secret-123" in row), None)
    check("the secret bytes never render inside the preview overlay",
          secret_row is None,
          "row=%s overlay=%s" % (secret_row, overlay_text))
    check("no share file exists before confirmation",
          not list(tui.export_dir.glob("session-share-*.json")),
          str(list(tui.export_dir.iterdir()))[:200])

    # n cancels: nothing written, the overlay closes.
    tui.type("n")
    tui.pump(0.6)
    check("n cancels the share with nothing written",
          not list(tui.export_dir.glob("session-share-*.json"))
          and "PREVIEW REDACTED SESSION SHARE" not in tui.text(),
          tui.dump()[-800:])

    # --- second /share, y confirms -----------------------------------------
    tui.type("i")
    tui.pump(0.3)
    tui.command("/share")
    reopened = wait_for(
        tui,
        lambda: "PREVIEW REDACTED SESSION SHARE" in tui.text(),
        20, "the share preview reopening",
    )
    check("the second /share reopens the preview", reopened, tui.dump()[-800:])
    tui.type("y")
    written = wait_for(
        tui,
        lambda: list(tui.export_dir.glob("session-share-*.json")),
        20, "the share export landing",
    )
    check("y writes the share export host-side", written, tui.dump()[-800:])
    files = list(tui.export_dir.glob("session-share-*.json"))
    check("exactly one share artifact exists", len(files) == 1,
          str(files)[:200])
    if files:
        content = files[0].read_text()
        check("the written document carries the share format marker",
              '"format": "nomo-session-share"' in content, content[:200])
        check("the written document is version 1",
              '"version": 1,' in content, content[:200])
        check("the written document carries the pinned key order",
              content.index('"format"') < content.index('"version"')
              < content.index('"title"') < content.index('"events"'),
              content[:200])
        check("the written document redacted the secret",
              "api_key=[redacted]" in content, content[:400])
        check("the secret bytes never reach the file",
              "fixture-secret-123" not in content, content[:400])
        check("usage rows never ride the share",
              '"kind": "usage"' not in content, content[-400:])
        check("no trailing newline, the JSON.stringify shape",
              not content.endswith("\n"), repr(content[-20:]))
    notice_landed = wait_for(
        tui,
        lambda: "Export:" in tui.text() and "bytes" in tui.text(),
        10, "the export result notice",
    )
    check("the export result notice surfaces the path and bytes",
          notice_landed, tui.dump()[-600:])

    # q exits clean with the alternate screen restored.
    tui.send("q")
    deadline = time.monotonic() + 8
    rc = None
    while time.monotonic() < deadline:
        rc = tui.poll()
        if rc is not None:
            break
        tui.pump(0.2)
    check("q exits the client with code 0", rc == 0, "rc=%s" % rc)
    raw = bytes(tui.output).decode("utf-8", "replace")
    check("the alternate screen restores on exit",
          "\x1b[?1049l" in raw, raw[-200:])
finally:
    tui.close()

print()
if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print("ALL PASS", flush=True)
