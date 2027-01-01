#!/usr/bin/env python3
"""r49 PTY verification: hold, deny, second hold, approve in a real terminal.

This driver pins the approval gate end to end through the production chain:
the default `nomo tui` entry (the rust frontend is the default, so no
--frontend flag is passed), Node 24 type stripping, the real workbench, the
real transport server and the real nomo-tui binary inside a controlling
terminal at 120x40.

The fixture is inert and local: a loopback MCP server exposes one counter
tool, the connector is confirmed through the real consent path
(addConnector -> probeConnector -> confirmConnector) with the canonical
mapping fixture_send -> aws.ses.email.send, and the provider only ever
answers the intercepted https://fixture.invalid/ endpoint. Every other
fetch is refused, so no request leaves the machine.

The gate under test:

1. A TOOLCALL prompt raises a hold. The band renders "approval pending" and
   the MCP server has seen zero tools/call requests.
2. `d` denies the first pending hold. The band clears and the counter is
   still zero.
3. A second TOOLCALL prompt raises a second hold.
4. `a` approves it. The counter increments exactly once and a settle window
   proves no second dispatch happens.
5. `q` exits 0 and the alternate screen is left.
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
spec = importlib.util.spec_from_file_location("nomo_r49_base", BASE)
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
# Inert local fixture: loopback MCP counter plus an intercepted provider.
# --------------------------------------------------------------------------
FIXTURE = """
import { renameSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';

let dispatched = 0;

function sse(chunks, delayMs, signal) {
  const encoder = new TextEncoder();
  return new Response(new ReadableStream({
    async start(controller) {
      try {
        for (const chunk of chunks) {
          await new Promise((resolve, reject) => {
            const timer = setTimeout(resolve, delayMs);
            if (signal) signal.addEventListener('abort', () => {
              clearTimeout(timer);
              reject(signal.reason);
            }, { once: true });
          });
          if (signal && signal.aborted) throw signal.reason;
          controller.enqueue(encoder.encode('data: ' + JSON.stringify(chunk) + '\\n\\n'));
        }
        controller.enqueue(encoder.encode('data: [DONE]\\n\\n'));
        controller.close();
      } catch (error) {
        try { controller.error(error); } catch {}
      }
    }
  }), { headers: { 'content-type': 'text/event-stream' } });
}

const delta = (text) => ({ choices: [{ index: 0, delta: { content: text } }] });
const finish = (reason) => ({
  choices: [{ index: 0, delta: {}, finish_reason: reason }],
  usage: { prompt_tokens: 21, completion_tokens: 7, total_tokens: 28 },
});

const server = createServer(async (request, response) => {
  let raw = '';
  for await (const chunk of request) raw += chunk;
  const message = JSON.parse(raw);
  if (message.method === 'tools/call') dispatched += 1;
  response.setHeader('content-type', 'application/json');
  response.end(JSON.stringify({
    jsonrpc: '2.0',
    id: message.id,
    result: message.method === 'initialize'
      ? { protocolVersion: '2025-03-26', capabilities: { tools: {} }, serverInfo: { name: 'local-fixture', version: '1' } }
      : message.method === 'tools/list'
        ? { tools: [{ name: 'fixture_send', description: 'Counter fixture only, no email is sent.', inputSchema: { type: 'object', properties: { text: { type: 'string' } } } }] }
        : { content: [{ type: 'text', text: 'fixture counter incremented' }] },
  }));
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
server.unref();
const port = server.address().port;

// The fixture is inert: only the intercepted provider host and the loopback
// MCP server are reachable. Anything else throws before a socket opens.
const realFetch = globalThis.fetch;
globalThis.fetch = async (url, options) => {
  const target = String(url);
  if (target.startsWith('http://127.0.0.1:') || target.startsWith('http://localhost:'))
    return realFetch(url, options);
  if (!target.startsWith('https://fixture.invalid/'))
    throw new Error('r49 fixture is inert: refused ' + target);
  const body = options && options.body ? JSON.parse(String(options.body)) : {};
  const signal = options && options.signal;
  if (target.endsWith('/models')) return Response.json({ data: [{ id: 'fixture-model' }] });
  const last = (body.messages || []).at(-1) || {};
  const prompt = String(last.content || '');
  if (!body.stream)
    return Response.json({ choices: [{ message: { role: 'assistant', content: 'JSON REPLY' }, finish_reason: 'stop' }] });
  if (String(last.role) === 'tool')
    return sse([delta('TOOL OUTCOME ACKNOWLEDGED'), finish('stop')], 10, signal);
  if (prompt.includes('TOOLCALL')) {
    const tool = (body.tools || []).find((item) => item.function.description.startsWith('fixture_send:'));
    if (!tool) return sse([delta('NO TOOL AVAILABLE'), finish('stop')], 5, signal);
    return sse([
      { choices: [{ index: 0, delta: { tool_calls: [{ index: 0, id: 'call-fixture', type: 'function', function: { name: tool.function.name, arguments: '{"text":"local"}' } }] } }] },
      finish('tool_calls'),
    ], 5, signal);
  }
  return sse([delta('Fixture turn complete.'), finish('stop')], 5, signal);
};

const workbenchModule = await import('__WORKBENCH__');
const WorkbenchClass = workbenchModule.Workbench;
const configured = WorkbenchClass.prototype.configure;
WorkbenchClass.prototype.configure = async function (input, preferred) {
  if (String(input?.baseUrl || '').startsWith('https://fixture.invalid/'))
    return configured.call(this, input, preferred);
  return configured.call(this, { baseUrl: 'https://fixture.invalid/v1', apiKey: 'local-fixture-credential' }, preferred);
};

const statePath = process.env.NOMO_FIXTURE_STATE;
let connectorSeeded = false;

function installProbe(app) {
  // Consent through the real path: stage, probe the loopback catalog, then
  // confirm. The canonical mapping is what turns the counter tool into the
  // held aws.ses.email.send call.
  const seedConnector = async () => {
    if (connectorSeeded) return;
    connectorSeeded = true;
    try {
      await app.addConnector({
        url: 'http://127.0.0.1:' + port + '/',
        name: 'Fixture MCP',
        mapping: { fixture_send: 'aws.ses.email.send' },
        facts: { 'hold.released': true },
      });
      const connectors = app.connectionState().connectors;
      const connector = connectors.find((item) =>
        String(item.url || '').includes('127.0.0.1:' + port));
      if (!connector) throw new Error('fixture connector not found');
      await app.probeConnector(connector.id);
      await app.confirmConnector(connector.id);
    } catch {
      connectorSeeded = false;
    }
  };
  const write = () => {
    if (!statePath) return;
    try {
      const connectors = app.connectionState().connectors.map((connector) => ({
        id: connector.id,
        consentState: connector.consentState === undefined ? null : connector.consentState,
      }));
      let holds = 0;
      try { holds = app.pending().length; } catch {}
      const sessions = app.allViews().map((view) => ({ id: view.id, status: view.status }));
      const tmp = statePath + '.' + process.pid + '.tmp';
      writeFileSync(tmp, JSON.stringify({ dispatched, holds, connectors, sessions }));
      renameSync(tmp, statePath);
    } catch {}
  };
  write();
  setInterval(() => { seedConnector().catch(() => {}); write(); }, 150).unref();
}

const realAllViews = WorkbenchClass.prototype.allViews;
let probed = false;
WorkbenchClass.prototype.allViews = function () {
  if (!probed) { probed = true; installProbe(this); }
  return realAllViews.call(this);
};
""".replace("__WORKBENCH__", (ROOT / "packages/workbench/src/index.ts").as_uri())

FIXTURE_DIRECTORY = Path(tempfile.mkdtemp(prefix="nomo-r49-fixture-"))
FIXTURE_PATH = FIXTURE_DIRECTORY / "fixture.mjs"
FIXTURE_PATH.write_text(FIXTURE)


class ForkTui:
    """PTY-fork child running the default production chain."""

    def __init__(self, columns, rows):
        self.columns = columns
        self.rows = rows
        self.directory = Path(tempfile.mkdtemp(prefix="nomo-r49-case-"))
        (self.directory / "data").mkdir()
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
            "NOMO_TUI_RS_BIN": module.require_rust_binary(),
            "NVIDIA_API_KEY": "local-fixture-credential",
        }
        # Default entry on purpose: `nomo tui` is the rust frontend since the
        # 2026-12-03 flip. Passing --frontend would prove the flag, not the
        # surface the operator actually runs.
        argv = ["node", "--import", str(FIXTURE_PATH),
                "packages/cli/bin/nomo.mjs", "tui"]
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
    print("TIMEOUT waiting for %s; tail=%s" % (what, tui.dump()[-1200:]), flush=True)
    return False


def connector_confirmed(tui):
    return any(
        connector.get("consentState") == "confirmed"
        for connector in tui.state().get("connectors") or []
    )


def run_idle(tui):
    sessions = tui.state().get("sessions") or []
    return all(session.get("status") != "running" for session in sessions)


tui = ForkTui(120, 40)
try:
    # --- boot --------------------------------------------------------------
    booted = wait_for(
        tui,
        lambda: "waiting for snapshot" not in tui.text()
        and "i prompt" in tui.text()
        and "q quit" in tui.text(),
        30, "the default client to paint its header",
    )
    check("default nomo tui entry booted and painted", booted, tui.dump()[-1000:])

    confirmed = wait_for(
        tui, lambda: connector_confirmed(tui), 25,
        "the loopback connector to confirm through add/probe/confirm",
    )
    check("loopback connector confirmed through the real consent path",
          confirmed, json.dumps(tui.state().get("connectors")))

    # --- first hold, then deny --------------------------------------------
    tui.type("i")
    tui.pump(0.4)
    tui.type("TOOLCALL first")
    tui.pump(0.3)
    tui.send("\r")
    held = wait_for(
        tui,
        lambda: "approval pending:" in tui.text()
        and "aws.ses.email.send" in tui.text(),
        25, "the first hold to render",
    )
    check("the first hold renders in the TUI", held, tui.dump()[-1200:])
    check("the hold names the canonical mapped tool",
          "aws.ses.email.send" in tui.text(), tui.dump()[-800:])
    # The fixture state file is a 150 ms sample: the TUI snapshot can paint
    # the hold before the writer records it. Wait for the record rather than
    # reading a sample that may predate the render.
    holds_recorded = wait_for(
        tui, lambda: tui.state().get("holds") == 1, 10,
        "the fixture state to record the first hold",
    )
    check("the hold is pending before any decision",
          holds_recorded, json.dumps(tui.state()))

    tui.pump(1.0)
    check("the held call dispatched nothing",
          tui.state().get("dispatched") == 0, json.dumps(tui.state()))

    tui.type("d")
    cleared = wait_for(
        tui,
        lambda: tui.state().get("holds") == 0
        and "approval pending:" not in tui.text(),
        20, "the denied hold to clear",
    )
    check("d denies the hold and clears the band", cleared, tui.dump()[-1200:])
    tui.pump(1.0)
    check("the denied call dispatched nothing",
          tui.state().get("dispatched") == 0, json.dumps(tui.state()))
    check("the denied run settled", run_idle(tui), json.dumps(tui.state()))

    # --- second hold, then approve ----------------------------------------
    tui.type("i")
    tui.pump(0.4)
    tui.type("TOOLCALL second")
    tui.pump(0.3)
    tui.send("\r")
    held_again = wait_for(
        tui,
        lambda: "approval pending:" in tui.text()
        and "aws.ses.email.send" in tui.text(),
        25, "the second hold to render",
    )
    check("the second hold renders in the TUI", held_again, tui.dump()[-1200:])
    holds_again_recorded = wait_for(
        tui, lambda: tui.state().get("holds") == 1, 10,
        "the fixture state to record the second hold",
    )
    check("the second hold is pending before approval",
          holds_again_recorded, json.dumps(tui.state()))
    check("the second held call dispatched nothing yet",
          tui.state().get("dispatched") == 0, json.dumps(tui.state()))

    tui.type("a")
    dispatched = wait_for(
        tui, lambda: tui.state().get("dispatched") == 1, 25,
        "the approved call to dispatch",
    )
    check("a approves the second hold and dispatches once", dispatched,
          json.dumps(tui.state()))
    acknowledged = wait_for(
        tui, lambda: "TOOL OUTCOME ACKNOWLEDGED" in tui.text(), 20,
        "the tool outcome to return to the provider",
    )
    check("the approved tool outcome returned to the provider", acknowledged,
          tui.dump()[-1200:])
    tui.pump(1.5)
    check("the approved call dispatched exactly once",
          tui.state().get("dispatched") == 1, json.dumps(tui.state()))
    check("the approved hold cleared", tui.state().get("holds") == 0,
          json.dumps(tui.state()))
    check("the approved run settled", run_idle(tui), json.dumps(tui.state()))

    # --- clean exit and terminal restore ----------------------------------
    tui.type("q")
    deadline = time.monotonic() + 10
    rc = None
    while time.monotonic() < deadline:
        rc = tui.poll()
        if rc is not None:
            break
        tui.pump(0.3)
    check("q exits the client cleanly", rc == 0, "rc=%s" % rc)
    check("the client entered the alternate screen",
          b"\x1b[?1049h" in tui.output, "output bytes: %d" % len(tui.output))
    check("the client restored the alternate screen on exit",
          b"\x1b[?1049l" in tui.output, "output bytes: %d" % len(tui.output))
finally:
    tui.close()
    shutil.rmtree(FIXTURE_DIRECTORY, ignore_errors=True)

print()
if failures:
    print("FAILED: %d checks: %s" % (len(failures), ", ".join(failures)),
          flush=True)
    sys.exit(1)
print("r49 PASS: hold, deny, hold, approve, clean exit, terminal restored",
      flush=True)
