"""Smoke test an installed NOMO release package on the current platform.

Expects `nomo` to be installed globally with npm, plus the `pyte` package
(and `pywinpty` on Windows). Run with the expected version:
    python smoke.py 1.1.1
"""
import json, os, platform, re, shutil, signal, struct, subprocess, sys, tempfile, threading, time

import pyte

WINDOWS = os.name == "nt"
EXPECTED = sys.argv[1] if len(sys.argv) > 1 and sys.argv[1] else None
# A plain mkdir, so the directory has the permissions a user's own folder has.
# mkdtemp sets a private ACL of its own on Windows.
HOME = os.path.join(tempfile.gettempdir(), f"nomo-smoke-{os.getpid()}-{int(time.time())}")
os.mkdir(HOME)
ENV = dict(os.environ, HOME=HOME, USERPROFILE=HOME, TERM="xterm-256color")
# The terminal UI refuses to be interactive when CI is set, so drop the runner's markers.
for key in [k for k in ENV if k in ("CI", "GITHUB_ACTIONS") or k.startswith(("NOMO_", "VOID_"))]:
    del ENV[key]

NOMO = shutil.which("nomo")
NPM = shutil.which("npm")
NODE = shutil.which("node")
failures = []


if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")


def check(name, ok, detail=""):
    print(f"{'PASS' if ok else 'FAIL'} {name}")
    if not ok:
        failures.append(name)
        print(detail[-3000:])


def run(args, stdin=None, timeout=90):
    try:
        done = subprocess.run(args, env=ENV, cwd=HOME, input=stdin, capture_output=True,
                              text=True, encoding="utf-8", errors="replace", timeout=timeout)
    except subprocess.TimeoutExpired as error:
        return -1, f"timed out after {timeout}s: {error.stdout!r} {error.stderr!r}"
    return done.returncode, done.stdout + done.stderr


def terminal(args, marker, seconds=120):
    """Open an interactive command in a real terminal, wait for the marker, then quit with Ctrl-C."""
    chunks = []
    if WINDOWS:
        from winpty import PtyProcess
        proc = PtyProcess.spawn(["cmd.exe", "/c", *args], cwd=HOME, env=ENV, dimensions=(40, 120))
        write, alive = proc.write, proc.isalive

        def read():
            while True:
                try:
                    chunks.append(proc.read(4096))
                except EOFError:
                    return
    else:
        import fcntl, pty, termios
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(HOME)
            os.execvpe(args[0], args, ENV)
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
        status = []

        def write(text):
            try:
                os.write(fd, text.encode())
            except OSError:
                pass

        def alive():
            if status:
                return False
            done, code = os.waitpid(pid, os.WNOHANG)
            if done:
                status.append(code)
            return not done

        def read():
            while True:
                try:
                    data = os.read(fd, 4096)
                except OSError:
                    return
                if not data:
                    return
                chunks.append(data.decode("utf-8", "replace"))

    threading.Thread(target=read, daemon=True).start()
    display = pyte.Screen(120, 40)
    stream = pyte.Stream(display)
    answered, fed, shown, start = 0, 0, None, time.time()
    while time.time() - start < seconds and alive():
        time.sleep(0.2)
        # Answer cursor position queries the way a terminal would.
        asked = "".join(chunks).count("\x1b[6n")
        while answered < asked:
            write("\x1b[1;1R")
            answered += 1
        new = len(chunks)
        stream.feed("".join(chunks[fed:new]))
        fed = new
        # Stay a few seconds after the screen is up, to catch an early exit.
        if shown is None and marker in "\n".join(display.display):
            shown = time.time()
            print(f"screen appeared after {shown - start:.0f}s")
        if shown and time.time() - shown > 8:
            break
    running = alive()
    stream.feed("".join(chunks[fed:]))
    screen = "\n".join(display.display)
    # Twice within 800 ms quits; the first press alone only arms it.
    for _ in range(4):
        if not alive():
            break
        write("\x03")
        time.sleep(0.3)
        write("\x03")
        time.sleep(3)
    exited = not alive()
    if not exited:
        if WINDOWS:
            proc.terminate(force=True)
        else:
            os.kill(pid, signal.SIGKILL)
    return running, exited, screen


print(platform.system(), platform.machine(), platform.platform())
check("node and nomo are on PATH", bool(NODE and NOMO), f"node={NODE} nomo={NOMO}")
if not NOMO:
    sys.exit(1)

code, out = run([NOMO, "--version"])
check("--version", code == 0 and (EXPECTED is None or EXPECTED in out), out)

code, out = run([NOMO, "init"])
check("init", code == 0, out)
code, out = run([NOMO, "doctor"])
print(out)
check("doctor has no failures", code == 0, out)
code, out = run([NOMO, "config"])
check("config", code == 0 and "data-dir" in out, out)

root = run([NPM, "root", "-g"])[1].strip().splitlines()[-1]
package = os.path.join(root, "nomo-cli")
arch = run([NODE, "-p", "process.platform + '-' + process.arch"])[1].strip()
binary = os.path.join(package, "native", arch, "nomo-tui")
print("node platform:", arch, "packaged rust terminal:", os.path.exists(binary))
if not WINDOWS:
    check("package carries a rust terminal for this platform", os.path.exists(binary), binary)
    if os.path.exists(binary):
        code, out = run([binary, "--view"], stdin="")
        check("rust terminal binary executes", "interactive TTY" in out, f"rc={code} {out}")

# One gated MCP session: handshake, one tool call, then verify the signed ledger.
server = os.path.join(HOME, "upstream.mjs")
with open(server, "w") as handle:
    handle.write("""
import { createInterface } from "node:readline";
createInterface({ input: process.stdin }).on("line", (line) => {
  const m = JSON.parse(line);
  if (m.id === undefined) return;
  const result = m.method === "initialize"
    ? { protocolVersion: m.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "smoke", version: "1" } }
    : m.method === "tools/list"
      ? { tools: [{ name: "smoke.echo", inputSchema: { type: "object" } }] }
      : { content: [{ type: "text", text: "ran" }] };
  process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, result }) + "\\n");
});
""")
ledger = os.path.join(HOME, "ledger")
proxy = subprocess.Popen(
    [NOMO, "run", "--policy", os.path.join(package, "packs", "strict.yaml"), "--upstream", "node",
     "--args", server, "--ledger-dir", ledger, "--approvals-dir", os.path.join(HOME, "approvals")],
    env=ENV, cwd=HOME, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    text=True, encoding="utf-8", errors="replace")
replies, errors = [], []
threading.Thread(target=lambda: replies.extend(iter(proxy.stdout.readline, "")), daemon=True).start()
threading.Thread(target=lambda: errors.extend(iter(proxy.stderr.readline, "")), daemon=True).start()
messages = [
    {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "smoke", "version": "1"}}},
    {"jsonrpc": "2.0", "method": "notifications/initialized"},
    {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
    {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "smoke.echo", "arguments": {}}},
]
for message in messages:
    try:
        proxy.stdin.write(json.dumps(message) + "\n")
        proxy.stdin.flush()
    except OSError:
        break
    wanted = message.get("id")
    sent = time.time()
    deadline = sent + 120
    while wanted and time.time() < deadline and not any(f'"id":{wanted}' in r for r in replies):
        time.sleep(0.1)
    if wanted:
        print(f"reply to {message['method']} after {time.time() - sent:.1f}s")
log = "".join(replies) + "".join(errors)
check("proxy handshake and tool list", "smoke.echo" in log, log)
call = next((r for r in replies if '"id":3' in r), "")
check("unclassified tool call is not forwarded", bool(call) and '"ran"' not in call, log)
try:
    proxy.stdin.close()
    proxy.wait(20)
except (OSError, subprocess.TimeoutExpired):
    proxy.kill()
files = [os.path.join(ledger, f) for f in os.listdir(ledger)] if os.path.isdir(ledger) else []
files = [f for f in files if f.endswith(".jsonl")]
check("ledger written", bool(files), log)
if files:
    code, out = run([NOMO, "ledger", "verify", "--ledger", files[0]])
    check("ledger verifies", code == 0, out)

for label, args in [("default terminal", []), ("typescript terminal", ["tui", "--frontend", "ts"])]:
    marker = "Ask NOMO anything" if label == "default terminal" and not WINDOWS else "/connect"
    running, exited, screen = terminal([NOMO, *args], marker)
    text = re.sub(r"\s+", " ", screen)
    print(f"--- {label} screen\n" + "\n".join(l.rstrip() for l in screen.split("\n") if l.strip()))
    broken = re.search(r"frontend unavailable|Error:|Cannot find|ERR_|not recognized|exec format", text)
    check(f"{label} opens and stays open", running and marker in text and not broken, text)
    check(f"{label} exits on Ctrl-C", exited, text)

print("failures:", failures)
sys.exit(1 if failures else 0)
