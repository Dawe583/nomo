#!/usr/bin/env python3
"""r50 PTY verification: the model picker surface in a real terminal.

The default `nomo tui` entry (rust frontend, no --frontend flag) runs inside
a controlling terminal against a local, inert fixture. The fixture publishes
a realistic multi-provider model catalog on the wire: attached and idle
providers, context windows that exercise the 128k, 200k and 1M formatting,
output caps, provider-reported prices and reasoning/vision/tool
capabilities.

The driver pins the picker's contract:

1. At 120x40 with color, /models paints rounded borders, the `model (new
   sessions)` header, the search bar, the match badge, provider status
   glyphs, capability badges, context formatting, the detail strip metadata
   and the active-model check.
2. No SGR background escape (`ESC[48;`) is ever emitted: the renderer never
   paints a terminal background.
3. Live typing filters and the badge shrinks; Backspace clears; Tab switches
   pane; PgDn, End and Home navigate; Enter selects and closes cleanly; Esc
   closes.
4. At 40x12 the typed filter needle stays visible instead of being truncated
   away.
5. `NOMO_TUI_SYMBOLS=ascii` degrades the chrome to `+---+` and `[R]`/`[V]`/
   `[T]` with no broken box glyphs.
6. `q` exits 0 and the alternate screen is restored.

Every fetch outside the intercepted provider host throws, so the fixture
cannot reach the network. Temp directories and children are removed in
`finally`.
"""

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
spec = importlib.util.spec_from_file_location("nomo_r50_base", BASE)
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


# --------------------------------------------------------------------------
# Inert local fixture: intercepted provider plus a multi-provider projection.
# --------------------------------------------------------------------------
FIXTURE = """
const realFetch = globalThis.fetch;
globalThis.fetch = async (url, options) => {
  const target = String(url);
  if (!target.startsWith('https://fixture.invalid/'))
    throw new Error('r50 fixture is inert: refused ' + target);
  if (target.endsWith('/models'))
    return Response.json({ data: [{ id: 'fixture-model' }] });
  return Response.json({
    choices: [{ message: { role: 'assistant', content: 'JSON REPLY' }, finish_reason: 'stop' }],
  });
};

const workbenchModule = await import('__WORKBENCH__');
const WorkbenchClass = workbenchModule.Workbench;
const configured = WorkbenchClass.prototype.configure;
WorkbenchClass.prototype.configure = async function (input, preferred) {
  if (String(input?.baseUrl || '').startsWith('https://fixture.invalid/'))
    return configured.call(this, input, preferred);
  return configured.call(this, { baseUrl: 'https://fixture.invalid/v1', apiKey: 'local-fixture-credential' }, preferred);
};

// The catalog the wire projects into the picker. `maxTokens` is the
// workbench field name; the transport renames it to `maxOutputTokens`.
WorkbenchClass.prototype.providerModelsProjection = function () {
  return {
    activeProviderId: 'fixture-zen',
    providers: [
      {
        id: 'fixture-zen',
        name: 'OpenCode Zen',
        attached: true,
        catalogStatus: 'ready',
        models: [
          {
            id: 'fixture-model',
            name: 'Fixture Model',
            contextWindow: 131072,
            maxTokens: 8192,
            inputPrice: '3.00',
            outputPrice: '15.00',
            capabilities: ['reasoning', 'vision', 'tools'],
          },
          {
            id: 'fixture-large',
            name: 'Fixture Large',
            contextWindow: 1048576,
            maxTokens: 65536,
            inputPrice: '5.00',
            outputPrice: '25.00',
            capabilities: ['vision', 'tools'],
          },
          {
            id: 'fixture-small',
            name: 'Fixture Small',
            contextWindow: 32768,
            maxTokens: 4096,
            inputPrice: '1.00',
            outputPrice: '5.00',
            capabilities: ['tools'],
          },
        ],
      },
      {
        id: 'fixture-anthropic',
        name: 'Anthropic',
        attached: true,
        catalogStatus: 'ready',
        models: [
          {
            id: 'fixture-200k',
            name: 'Fixture 200k',
            contextWindow: 204800,
            maxTokens: 32768,
            inputPrice: '3.00',
            outputPrice: '15.00',
            capabilities: ['reasoning', 'tools'],
          },
        ],
      },
      {
        id: 'fixture-ollama',
        name: 'Ollama',
        attached: false,
        catalogStatus: 'idle',
        models: [],
      },
    ],
  };
};
""".replace("__WORKBENCH__", (ROOT / "packages/workbench/src/index.ts").as_uri())

FIXTURE_DIRECTORY = Path(tempfile.mkdtemp(prefix="nomo-r50-fixture-"))
FIXTURE_PATH = FIXTURE_DIRECTORY / "fixture.mjs"
FIXTURE_PATH.write_text(FIXTURE)


class ForkTui:
    """PTY-fork child running the default production chain."""

    def __init__(self, columns, rows, ascii_symbols=False):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r50-case-"))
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
            "NOMO_TUI_RS_BIN": module.require_rust_binary(),
            "NVIDIA_API_KEY": "local-fixture-credential",
        }
        if ascii_symbols:
            env["NOMO_TUI_SYMBOLS"] = "ascii"
        argv = [
            "node",
            "--import",
            str(FIXTURE_PATH),
            "packages/cli/bin/nomo.mjs",
            "tui",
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
        tui.pump(0.2)
        if predicate():
            return True
    print("TIMEOUT waiting for %s; tail=%s" % (what, tui.dump()[-1400:]), flush=True)
    return False


def exit_clean(tui, what):
    tui.type("q")
    deadline = time.monotonic() + 10
    rc = None
    while time.monotonic() < deadline:
        rc = tui.poll()
        if rc is not None:
            break
        tui.pump(0.3)
    check("%s q exits cleanly" % what, rc == 0, "rc=%s" % rc)
    check(
        "%s restored the alternate screen" % what,
        b"\x1b[?1049h" in tui.output and b"\x1b[?1049l" in tui.output,
        "output bytes: %d" % len(tui.output),
    )


# --------------------------------------------------------------------------
# 1. Wide, color, unicode: the full picker surface.
# --------------------------------------------------------------------------
tui = ForkTui(120, 40)
try:
    check("client booted at 120x40", tui.boot(), tui.dump()[-1000:])

    # Make the fixture model the pending selection so the active check is
    # real. The catalog is already on the wire once the first frame painted.
    tui.command("/model fixture-model", 0.6)
    chosen = wait_for(
        tui,
        lambda: "next sessions will use model fixture-model" in tui.text(),
        10,
        "the /model selection notice",
    )
    check(
        "/model fixture-model records the pending selection", chosen, tui.dump()[-800:]
    )

    tui.command("/models", 0.8)
    opened = wait_for(
        tui,
        lambda: "model (new sessions)" in tui.text(),
        15,
        "the model picker to open",
    )
    check("/models opens the picker", opened, tui.dump()[-1400:])
    text = tui.text()

    for glyph, label in [
        ("\u256d", "top left"),
        ("\u256e", "top right"),
        ("\u2570", "bottom left"),
        ("\u256f", "bottom right"),
    ]:
        check(
            "the picker paints the %s rounded corner" % label,
            glyph in text,
            tui.dump()[-1400:],
        )
    check(
        "the header carries the picker icon and scope",
        "\u25c8 model (new sessions)" in text,
        tui.dump()[-1400:],
    )
    check("the search bar carries its icon", "\u2315" in text, tui.dump()[-1400:])
    check(
        "the match badge counts the provider's models",
        "3/3" in text,
        tui.dump()[-1400:],
    )
    check(
        "attached and idle provider glyphs both paint",
        "\u25cf" in text and "\u25cb" in text,
        tui.dump()[-1400:],
    )
    check(
        "reasoning, vision and tool capability badges paint",
        "\u26a1" in text and "\u25c9" in text and "\u2692" in text,
        tui.dump()[-1400:],
    )
    check(
        "128k and 1M context windows format in the list",
        "128k" in text and "1M" in text,
        tui.dump()[-1400:],
    )
    check("the active model carries the check", "\u2713" in text, tui.dump()[-1400:])
    check(
        "the detail strip carries the output cap", "8k out" in text, tui.dump()[-1400:]
    )
    check(
        "the detail strip carries both prices",
        "3.00 in / 15.00 out" in text,
        tui.dump()[-1400:],
    )
    check(
        "the detail strip carries the capability words",
        "reasoning \u00b7 vision \u00b7 tools" in text,
        tui.dump()[-1400:],
    )
    check(
        "no SGR background escape is emitted",
        b"\x1b[48;" not in tui.output,
        "output bytes: %d" % len(tui.output),
    )

    # --- live filter, badge shrink, Backspace clear ------------------------
    tui.type("fixture-l")
    tui.pump(0.6)
    filtered = tui.text()
    check(
        "typing filters the model list",
        "fixture-large" in filtered and "fixture-small" not in filtered,
        tui.dump()[-1400:],
    )
    check(
        "the match badge shrinks with the filter", "1/3" in filtered, tui.dump()[-1400:]
    )
    tui.type("\x7f" * len("fixture-l"))
    tui.pump(0.6)
    cleared = tui.text()
    check("Backspace clears the filter", "3/3" in cleared, tui.dump()[-1400:])

    # --- End, Home, PgDn navigate the selection ----------------------------
    tui.send("\x1b[F")  # End
    tui.pump(0.5)
    check(
        "End selects the last model",
        "Fixture Small" in tui.text() and "fixture-small" in tui.text(),
        tui.dump()[-1400:],
    )
    tui.send("\x1b[H")  # Home
    tui.pump(0.5)
    check(
        "Home selects the first model",
        "Fixture Model" in tui.text() and "fixture-model" in tui.text(),
        tui.dump()[-1400:],
    )
    tui.send("\x1b[6~")  # PageDown
    tui.pump(0.5)
    check(
        "PgDn pages to the last model",
        "Fixture Small" in tui.text() and "fixture-small" in tui.text(),
        tui.dump()[-1400:],
    )

    # --- Tab to providers, Down to Anthropic, Enter back to models ---------
    tui.send("\t")
    tui.pump(0.4)
    tui.send("\x1b[B")  # Down
    tui.pump(0.4)
    tui.send("\r")
    tui.pump(0.6)
    switched = tui.text()
    check(
        "Tab and Down reach the second attached provider",
        "fixture-200k" in switched and "200k" in switched,
        tui.dump()[-1400:],
    )
    check(
        "the second provider reports its single model",
        "models (1)" in switched,
        tui.dump()[-1400:],
    )

    # --- Enter selects the model and closes the picker ---------------------
    tui.send("\x1b[F")
    tui.pump(0.4)
    tui.send("\r")
    selected = wait_for(
        tui,
        lambda: "next sessions will use model fixture-200k" in tui.text(),
        10,
        "the Enter selection notice",
    )
    check("Enter selects the model cleanly", selected, tui.dump()[-1400:])
    check(
        "Enter closes the picker",
        "model (new sessions)" not in tui.text(),
        tui.dump()[-1400:],
    )

    # --- reopen and Esc closes --------------------------------------------
    tui.command("/models", 0.8)
    reopened = wait_for(
        tui,
        lambda: "model (new sessions)" in tui.text(),
        10,
        "the picker to reopen",
    )
    check("the picker reopens for the Esc case", reopened, tui.dump()[-1400:])
    tui.send("\x1b")
    tui.pump(0.6)
    check(
        "Esc closes the picker",
        "model (new sessions)" not in tui.text(),
        tui.dump()[-1400:],
    )

    exit_clean(tui, "wide")
finally:
    tui.close()

# --------------------------------------------------------------------------
# 2. Narrow 40x12: the filter needle stays visible.
# --------------------------------------------------------------------------
narrow = ForkTui(40, 12)
try:
    check("client booted at 40x12", narrow.boot(), narrow.dump()[-1000:])
    narrow.command("/models", 0.8)
    opened = wait_for(
        narrow,
        lambda: "model (new sessions)" in narrow.text(),
        15,
        "the narrow picker to open",
    )
    check("the picker opens at 40x12", opened, narrow.dump()[-1400:])
    narrow.type("fixture-larg")
    narrow.pump(0.6)
    needle = narrow.text()
    check(
        "the typed needle stays visible at 40 columns",
        "fixture-larg" in needle,
        narrow.dump()[-1400:],
    )
    check("the narrow badge still counts", "1/3" in needle, narrow.dump()[-1400:])
    # The first Esc clears a models-side filter; the second closes. A single
    # Esc would leave the picker open and capture q as a filter character.
    narrow.send("\x1b")
    narrow.pump(0.4)
    narrow.send("\x1b")
    narrow.pump(0.5)
    check(
        "two Esc presses close the filtered narrow picker",
        "model (new sessions)" not in narrow.text(),
        narrow.dump()[-1400:],
    )
    exit_clean(narrow, "narrow")
finally:
    narrow.close()

# --------------------------------------------------------------------------
# 3. ASCII symbols: the chrome degrades without broken box glyphs.
# --------------------------------------------------------------------------
ascii_tui = ForkTui(120, 40, ascii_symbols=True)
try:
    check(
        "client booted with NOMO_TUI_SYMBOLS=ascii",
        ascii_tui.boot(),
        ascii_tui.dump()[-1000:],
    )
    ascii_tui.command("/models", 0.8)
    opened = wait_for(
        ascii_tui,
        lambda: "model (new sessions)" in ascii_tui.text(),
        15,
        "the ascii picker to open",
    )
    check("the ascii picker opens", opened, ascii_tui.dump()[-1400:])
    ascii_text = ascii_tui.text()
    check(
        "ascii chrome uses +---+ borders", "+-" in ascii_text, ascii_tui.dump()[-1400:]
    )
    check(
        "ascii capability badges degrade to [R] [V] [T]",
        "[R]" in ascii_text and "[V]" in ascii_text and "[T]" in ascii_text,
        ascii_tui.dump()[-1400:],
    )
    check(
        "ascii paints no rounded corner glyph",
        all(g not in ascii_text for g in ["\u256d", "\u256e", "\u2570", "\u256f"]),
        ascii_tui.dump()[-1400:],
    )
    check(
        "ascii paints no unicode capability glyph",
        all(g not in ascii_text for g in ["\u26a1", "\u25c9", "\u2692"]),
        ascii_tui.dump()[-1400:],
    )
    ascii_tui.send("\x1b")
    ascii_tui.pump(0.4)
    exit_clean(ascii_tui, "ascii")
finally:
    ascii_tui.close()

shutil.rmtree(FIXTURE_DIRECTORY, ignore_errors=True)
shutil.rmtree(module.SCRATCH, ignore_errors=True)

print()
if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)), flush=True)
    sys.exit(1)
print(
    "r50 PASS: model picker chrome, metadata, filter, navigation, ascii, exit",
    flush=True,
)
