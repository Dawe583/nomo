# Build the final r18 fixture: adapt base.py's FIXTURE so it (a) reports
# stream usage, (b) configures Workbench prototype directly, (c) writes a
# lightweight probe of workbench usage events.
src = open('/tmp/nomo-r18-pty/base.py').read()

# --- 1. swap the WorkspaceTui prototype patch for a Workbench-level one ---
start = src.index("const { WorkspaceTui } = await import('__WORKSPACE__');")
end = src.index('""".replace("__WORKSPACE__", WORKSPACE_MODULE)')
block_old = src[start:end]

block_new = """const workbenchModule = await import('__WORKBENCH__');
const WorkbenchClass = workbenchModule.Workbench;
const configured = WorkbenchClass.prototype.configure;
WorkbenchClass.prototype.configure = async function (input, preferred) {
  if (String(input?.baseUrl || '').startsWith('https://fixture.invalid/'))
    return configured.call(this, input, preferred);
  return configured.call(this, { baseUrl: 'https://fixture.invalid/v1', apiKey: 'local-fixture-credential' }, preferred);
};
const constructed = WorkbenchClass.prototype.constructor;
// Probe: usage events are the exact input the transport server aggregates
// into usagePanel; writing them out makes the wire input verifiable.
const appendEventProbe = (app) => {
  const statePath = process.env.NOMO_FIXTURE_STATE;
  const write = () => {
    try {
      const views = app.allViews();
      const usage = views.flatMap((view) =>
        view.events.filter((event) => event.kind === 'usage').map((event) => event.payload));
      const rows = views.map((view) => ({
        id: view.id, status: view.status,
        answers: view.events.filter((e) => e.type === 'message.completed' && e.kind === 'assistant').map((e) => String(e.text)),
      }));
      const tmp = statePath + '.' + process.pid + '.tmp';
      require('node:fs').writeFileSync(tmp, JSON.stringify({ usage, sessions: rows }));
      require('node:fs').renameSync(tmp, statePath);
    } catch {}
  };
  write();
  setInterval(write, 150);
};
const realConstructor = WorkbenchClass.prototype.constructor;
// Hook the constructor through a wrapping class replacement is fragile;
// instead probe lazily: patch allViews once so the first call installs the probe.
const realAllViews = WorkbenchClass.prototype.allViews;
let probed = false;
WorkbenchClass.prototype.allViews = function () {
  if (!probed) { probed = true; appendEventProbe(this); }
  return realAllViews.call(this);
};
"""
# ESM has no require — use dynamic import instead in the probe.
block_new = block_new.replace("require('node:fs')", "globalThis.__fsProbe")
block_new = ("globalThis.__fsProbe = await import('node:fs');\n" + block_new)

src = src[:start] + block_new + src[end:]

# --- 2. workbench module import path replacement ---
src = src.replace('""".replace("__WORKSPACE__", WORKSPACE_MODULE)',
                  '""".replace("__WORKBENCH__", WORKBENCH_MODULE)')
# add WORKBENCH_MODULE constant after WORKSPACE_MODULE
src = src.replace(
    'WORKSPACE_MODULE = (ROOT / "packages/cli/src/tui/workspace.ts").as_uri()',
    'WORKSPACE_MODULE = (ROOT / "packages/cli/src/tui/workspace.ts").as_uri()\nWORKBENCH_MODULE = (ROOT / "packages/workbench/src/index.ts").as_uri()')

open('/tmp/nomo-r18-pty/base.py','w').write(src)
print("fixture rebuilt; verify syntax-ish")
