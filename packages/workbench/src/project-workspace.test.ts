import { RecoveryConflict } from "./project-workspace.ts";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import {
  link,
  lstat,
  mkdir,
  mkdtemp,
  open,
  readFile,
  readdir,
  realpath,
  stat,
  symlink,
  rm,
  unlink,
  writeFile,
} from "node:fs/promises";
import { homedir, hostname, tmpdir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import { dataDir } from "../../ledger/src/paths.ts";
import {
  assertProjectWorkspaceLimits,
  applyProjectWorkspaceChange,
  locateProjectEdit,
  writeProjectBatch, reverseProjectBatch, BatchRollbackError, type BatchEdit,
  stageProjectLines,
  createProjectWorkspace,
  deleteProjectWorkspace,
  listProjectWorkspaces,
  projectWorkspaceDiff,
  projectWorkspaceStatus,
  PROJECT_WORKSPACE_LIMITS,
} from "./project-workspace.ts";

async function gitProject(t: TestContext) {
  const fixture = await mkdtemp(join(tmpdir(), "nomo-project-workspace-"));
  const root = join(fixture, "project");
  if (process.platform === "win32")
    await mkdir(dataDir(homedir()), { recursive: true, mode: 0o700 });
  const dataRoot = process.platform === "win32"
    ? await mkdtemp(join(dataDir(homedir()), "nomo-project-workspace-data-"))
    : join(fixture, "workbench");
  if (process.platform === "win32")
    t.after(() => rm(dataRoot, { recursive: true, force: true }));
  const outside = join(fixture, "outside.txt");
  await mkdir(root);
  await writeFile(outside, "outside-secret");
  const git = (args: string[]) =>
    execFileSync("git", args, { cwd: root, stdio: "ignore" });
  git(["init", "--quiet"]);
  git(["config", "user.name", "NOMO fixture"]);
  git(["config", "user.email", "nomo-fixture@example.invalid"]);
  await writeFile(join(root, ".git/info/exclude"), "global-ignore.md\n");
  await writeFile(join(root, ".gitignore"), ".env.local\nnode_modules/\n.cache/\n");
  await writeFile(join(root, "global-ignore.md"), "ignored by Git exclude");
  await mkdir(join(root, "src"), { recursive: true });
  await writeFile(join(root, "src/main.ts"), "export const answer = 42;\n");
  await writeFile(join(root, ".env.local"), "ignored-secret");
  await writeFile(join(root, ".env.production"), "tracked-secret");
  await writeFile(join(root, "token.pem"), "key-material");
  await writeFile(join(root, "id_rsa"), "private-key");
  await mkdir(join(root, "secrets"), { recursive: true });
  await writeFile(join(root, "secrets/token"), "secret");
  await mkdir(join(root, "credentials"), { recursive: true });
  await writeFile(join(root, "credentials/cloud.json"), "credential");
  await mkdir(join(root, "packages/cli/src/tui"), { recursive: true });
  await writeFile(join(root, "packages/cli/src/tui/workspace.ts"), "tui-source");
  await mkdir(join(root, "SeCrEtS"), { recursive: true });
  await writeFile(join(root, "SeCrEtS/uppercase"), "secret");
  await mkdir(join(root, "Packages/CLI/src/TUI"), { recursive: true });
  await writeFile(join(root, "Packages/CLI/src/TUI/Workspace.ts"), "tui-case");
  await writeFile(join(root, "id_rsa_backup"), "private-key");
  await mkdir(join(root, "node_modules/pkg"), { recursive: true });
  await writeFile(join(root, "node_modules/pkg/index.js"), "ignored-build");
  await mkdir(join(root, ".cache"), { recursive: true });
  await writeFile(join(root, ".cache/output"), "ignored-cache");
  await symlink(outside, join(root, "src/escape.ts"));
  git(["add", "-A"]);
  await writeFile(join(root, "notes.md"), "untracked but allowed\n");
  return { fixture, root, dataRoot, git };
}

test("a stale workspace preparation lock is reclaimed safely", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const hex = createHash("sha256").update(await realpath(root)).digest("hex");
  const workspacesRoot = join(dataRoot, "project-workspaces");
  await mkdir(workspacesRoot, { recursive: true, mode: 0o700 });
  const lockPath = join(workspacesRoot, `.${hex}.lock`);
  await writeFile(
    lockPath,
    JSON.stringify({ host: hostname(), pid: 2_147_483_647, nonce: "a".repeat(32) }),
    { flag: "wx", mode: 0o600 },
  );

  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  assert.equal((await stat(workspace.directory)).isDirectory(), true);
  assert.equal(await lstat(lockPath).then(() => true, () => false), false);
});

test("an active workspace preparation lock is preserved", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const hex = createHash("sha256").update(await realpath(root)).digest("hex");
  const workspacesRoot = join(dataRoot, "project-workspaces");
  await mkdir(workspacesRoot, { recursive: true, mode: 0o700 });
  const lockPath = join(workspacesRoot, `.${hex}.lock`);
  const lockContent = JSON.stringify({ host: hostname(), pid: process.pid, nonce: "b".repeat(32) });
  await writeFile(lockPath, lockContent, { flag: "wx", mode: 0o600 });

  await assert.rejects(
    createProjectWorkspace({ projectRoot: root, dataRoot }),
    /being prepared/i,
  );
  assert.equal(await readFile(lockPath, "utf8"), lockContent);
});

test("project copy contains allowed files only and never follows symlinks", async (t) => {
  const { fixture, root, dataRoot, git } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  git(["config", "core.fsmonitor", join(fixture, "must-not-run")]);

  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  const copied = new Set(await readdir(workspace.source));
  assert.ok(copied.has("src"));
  assert.ok(copied.has("notes.md"));
  assert.equal(await readFile(join(workspace.source, "src/main.ts"), "utf8"), "export const answer = 42;\n");
  assert.equal(await readFile(join(workspace.source, "notes.md"), "utf8"), "untracked but allowed\n");
  assert.equal(await lstat(join(workspace.source, "src/escape.ts")).then(() => true, () => false), false);

  for (const path of [
    ".git",
    ".env.local",
    ".env.production",
    "token.pem",
    "id_rsa",
    "secrets",
    "credentials",
    "packages",
    "nested",
    "node_modules",
    ".cache",
    "Packages",
    "global-ignore.md",
    "SeCrEtS",
  ]) {
    assert.equal(copied.has(path), false, `${path} must not enter the copy`);
  }
  assert.equal(await readFile(workspace.manifestPath, "utf8").then((text) => text.includes("tracked-secret")), false);
  assert.equal(await readFile(workspace.ownerPath, "utf8").then((text) => text.includes(root)), false);
  assert.equal(
    workspace.rootDigest,
    `sha256:${createHash("sha256").update(await realpath(root)).digest("hex")}`,
  );
  assert.equal((await stat(workspace.directory)).isDirectory(), true);
  if (process.platform !== "win32") {
    assert.equal((await stat(workspace.directory)).mode & 0o777, 0o700);
    assert.equal((await stat(join(workspace.source, "src/main.ts"))).mode & 0o777, 0o600);
  }
  await writeFile(join(workspace.source, "src/main.ts"), "agent edit");
  assert.equal(await readFile(join(root, "src/main.ts"), "utf8"), "export const answer = 42;\n");
});

test("workspace status and one-file diff compare changes to the confirmed baseline", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  await writeFile(join(workspace.source, "src/main.ts"), "export const answer = 43;\n");
  await writeFile(join(workspace.source, "new.ts"), "export const added = true;\n");
  await unlink(join(workspace.source, "notes.md"));
  await symlink(join(fixture, "outside.txt"), join(workspace.source, "escape-secret.ts"));
  await mkdir(join(workspace.source, "packages/cli/src/tui"), { recursive: true });
  await writeFile(join(workspace.source, "packages/cli/src/tui/hidden.ts"), "must not appear");

  const status = await projectWorkspaceStatus(workspace);
  assert.deepEqual(
    status.changes.map(({ path, operation }) => ({ path, operation })),
    [
      { path: "new.ts", operation: "add" },
      { path: "notes.md", operation: "delete" },
      { path: "src/main.ts", operation: "update" },
    ],
  );
  const diff = await projectWorkspaceDiff(workspace, "src/main.ts");
  assert.equal(diff.digest, status.changes.find((change) => change.path === "src/main.ts")!.digest);
  assert.match(diff.file.diff, /-export const answer = 42;/);
  assert.match(diff.file.diff, /\+export const answer = 43;/);
  await assert.rejects(projectWorkspaceDiff(workspace, "src/main.ts", 16), /limit/i);
  await assert.rejects(
    projectWorkspaceDiff(workspace, "packages/cli/src/tui/hidden.ts"),
    /not permitted/i,
  );
  await assert.rejects(projectWorkspaceDiff(workspace, ".env.production"), /not permitted/i);
  assert.equal(await readFile(join(root, "src/main.ts"), "utf8"), "export const answer = 42;\n");

  await writeFile(join(workspace.source, "src/main.ts"), "export const answer = 44;\n");
  const refreshed = await projectWorkspaceDiff(workspace, "src/main.ts");
  assert.notEqual(refreshed.digest, diff.digest);
  await writeFile(join(workspace.source, "src/main.ts"), "x".repeat(32_768));
  await assert.rejects(
    projectWorkspaceDiff(workspace, "src/main.ts", 32_768),
    /limit/i,
  );
});

test("apply requires the current digest, preserves verified backup, and replays safely", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  await writeFile(join(workspace.source, "src/main.ts"), "export const answer = 43;\n");
  const diff = await projectWorkspaceDiff(workspace, "src/main.ts");

  await assert.rejects(
    applyProjectWorkspaceChange(workspace, "src/main.ts", "0".repeat(64)),
    /digest|stale/i,
  );
  assert.equal(await readFile(join(root, "src/main.ts"), "utf8"), "export const answer = 42;\n");
  const applied = await applyProjectWorkspaceChange(workspace, "src/main.ts", diff.digest);
  assert.equal(applied.alreadyApplied, false);
  assert.equal(await readFile(join(root, "src/main.ts"), "utf8"), "export const answer = 43;\n");
  const backups = await readdir(workspace.backups);
  assert.equal(backups.length, 1);
  assert.equal(await readFile(join(workspace.backups, backups[0]!), "utf8"), "export const answer = 42;\n");

  const replay = await applyProjectWorkspaceChange(workspace, "src/main.ts", diff.digest);
  assert.equal(replay.alreadyApplied, true);
  await writeFile(join(workspace.source, "src/main.ts"), "export const answer = 44;\n");
  await assert.rejects(
    applyProjectWorkspaceChange(workspace, "src/main.ts", diff.digest),
    /digest|stale/i,
  );
  assert.equal(await readFile(join(root, "src/main.ts"), "utf8"), "export const answer = 43;\n");
});

test("apply refuses a changed original and does not overwrite it", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  await writeFile(join(workspace.source, "src/main.ts"), "agent version\n");
  const diff = await projectWorkspaceDiff(workspace, "src/main.ts");
  await writeFile(join(root, "src/main.ts"), "user version\n");

  await assert.rejects(
    applyProjectWorkspaceChange(workspace, "src/main.ts", diff.digest),
    /conflict|changed/i,
  );
  assert.equal(await readFile(join(root, "src/main.ts"), "utf8"), "user version\n");
});

test("symlink replacements are neither reported as deletions nor exposed by diff", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  await unlink(join(workspace.source, "src/main.ts"));
  await symlink(join(fixture, "outside.txt"), join(workspace.source, "src/main.ts"));

  const status = await projectWorkspaceStatus(workspace);
  assert.equal(status.changes.some((change) => change.path === "src/main.ts"), false);
  await assert.rejects(projectWorkspaceDiff(workspace, "src/main.ts"), /pending change|changed/i);
  await assert.rejects(
    applyProjectWorkspaceChange(workspace, "src/main.ts", "a".repeat(64)),
    /stale|digest/i,
  );
});

test("explicit apply safely creates additions and backs up deletions", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  await writeFile(join(workspace.source, "src/added.ts"), "export const added = true;\n");
  await unlink(join(workspace.source, "notes.md"));
  const added = await projectWorkspaceDiff(workspace, "src/added.ts");
  const deleted = await projectWorkspaceDiff(workspace, "notes.md");

  await applyProjectWorkspaceChange(workspace, "src/added.ts", added.digest);
  assert.equal(await readFile(join(root, "src/added.ts"), "utf8"), "export const added = true;\n");
  await applyProjectWorkspaceChange(workspace, "notes.md", deleted.digest);
  assert.equal(await lstat(join(root, "notes.md")).then(() => true, () => false), false);
  const backups = await readdir(workspace.backups);
  assert.equal(backups.length, 1);
  assert.equal(await readFile(join(workspace.backups, backups[0]!), "utf8"), "untracked but allowed\n");
});

test("saved workspace catalog exposes only metadata and explicit deletion removes its owned copy", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  const initial = await listProjectWorkspaces(dataRoot);
  assert.deepEqual(initial, [{
    rootDigest: workspace.rootDigest,
    displayName: workspace.displayName,
    fileCount: workspace.manifest.fileCount,
    totalBytes: workspace.manifest.totalBytes,
    hasChanges: false,
    requiresConfirmation: true,
  }]);
  assert.equal(JSON.stringify(initial).includes(root), false);

  await writeFile(join(workspace.source, "src/main.ts"), "unapproved change");
  const changed = await listProjectWorkspaces(dataRoot);
  assert.equal(changed[0]!.hasChanges, true);
  assert.equal(JSON.stringify(changed).includes("unapproved change"), false);
  await deleteProjectWorkspace(dataRoot, workspace.rootDigest);
  assert.deepEqual(await readdir(join(dataRoot, "project-workspaces")), []);
});
test("workspace confirmation restores its copy without overwriting agent edits", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  const changed = "agent-owned content\n";
  await writeFile(join(workspace.source, "src/main.ts"), changed);
  const restored = await createProjectWorkspace({ projectRoot: root, dataRoot });
  assert.equal(restored.source, workspace.source);
  assert.equal(await readFile(join(restored.source, "src/main.ts"), "utf8"), changed);
  assert.equal(await readFile(join(root, "src/main.ts"), "utf8"), "export const answer = 42;\n");
});

test("non-Git roots fail without publishing a partial workspace", async (t) => {
  const fixture = await mkdtemp(join(tmpdir(), "nomo-project-workspace-nogit-"));
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const root = join(fixture, "project");
  const dataRoot = join(fixture, "workbench");
  await mkdir(root);
  await writeFile(join(root, "main.ts"), "source");
  await assert.rejects(
    createProjectWorkspace({ projectRoot: root, dataRoot }),
    /git|project/i,
  );
  assert.deepEqual(await readdir(join(dataRoot, "project-workspaces")), []);
});
test("project subdirectories and parent directories are not Git roots", async (t) => {
  const { fixture, root } = await gitProject(t);
  if (process.platform === "win32")
    await mkdir(dataDir(homedir()), { recursive: true, mode: 0o700 });
  const dataRoot = await mkdtemp(join(
    process.platform === "win32" ? dataDir(homedir()) : tmpdir(),
    "nomo-project-workspace-data-",
  ));
  t.after(() => rm(fixture, { recursive: true, force: true }));
  t.after(() => rm(dataRoot, { recursive: true, force: true }));
  for (const projectRoot of [fixture, join(root, "src")]) {
    await assert.rejects(
      createProjectWorkspace({ projectRoot, dataRoot }),
      /root of its Git working tree/i,
    );
  }
  assert.deepEqual(await readdir(join(dataRoot, "project-workspaces")), []);
});

test("oversized files fail without publishing a partial workspace", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const oversized = await open(join(root, "oversized.bin"), "w");
  try {
    await oversized.truncate(PROJECT_WORKSPACE_LIMITS.fileBytes + 1);
  } finally {
    await oversized.close();
  }
  await assert.rejects(
    createProjectWorkspace({ projectRoot: root, dataRoot }),
    /per-file limit/i,
  );
  assert.deepEqual(await readdir(join(dataRoot, "project-workspaces")), []);
});

test("hard-linked files fail closed instead of copying an external inode", async (t) => {
  const { fixture, root, dataRoot, git } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  await link(join(root, "src/main.ts"), join(root, "src/linked.ts"));
  git(["add", "src/linked.ts"]);
  await assert.rejects(
    createProjectWorkspace({ projectRoot: root, dataRoot }),
    /hard links/i,
  );
  assert.deepEqual(await readdir(join(dataRoot, "project-workspaces")), []);
});

test("workspace limits accept exact boundaries and reject each overflow", () => {
  assert.doesNotThrow(() => assertProjectWorkspaceLimits(
    PROJECT_WORKSPACE_LIMITS.files,
    PROJECT_WORKSPACE_LIMITS.fileBytes,
    PROJECT_WORKSPACE_LIMITS.totalBytes,
  ));
  assert.throws(
    () => assertProjectWorkspaceLimits(PROJECT_WORKSPACE_LIMITS.files + 1, 0, 0),
    /too many/i,
  );
  assert.throws(
    () => assertProjectWorkspaceLimits(1, PROJECT_WORKSPACE_LIMITS.fileBytes + 1, 0),
    /per-file/i,
  );
  assert.throws(
    () => assertProjectWorkspaceLimits(1, 0, PROJECT_WORKSPACE_LIMITS.totalBytes + 1),
    /total/i,
  );
});
test("Git entry count above the workspace limit publishes no copy", async (t) => {
  const { fixture, root, dataRoot, git } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const objectId = execFileSync("git", ["hash-object", "-w", "--stdin"], {
    cwd: root,
    input: "",
    encoding: "utf8",
  }).trim();
  const indexEntries = Array.from(
    { length: PROJECT_WORKSPACE_LIMITS.files + 1 },
    (_, index) => `100644 ${objectId}\tindexed/${String(index).padStart(6, "0")}.ts\n`,
  ).join("");
  execFileSync("git", ["update-index", "--index-info"], { cwd: root, input: indexEntries });
  git(["config", "core.fsmonitor", join(fixture, "must-not-run")]);
  await assert.rejects(
    createProjectWorkspace({ projectRoot: root, dataRoot }),
    /too many/i,
  );
  assert.deepEqual(await readdir(join(dataRoot, "project-workspaces")), []);
});
test("an invalid ownership marker never authorizes an existing workspace", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  await writeFile(
    workspace.ownerPath,
    JSON.stringify({ version: 1, rootDigest: `sha256:${"0".repeat(64)}` }),
  );
  await assert.rejects(
    createProjectWorkspace({ projectRoot: root, dataRoot }),
    /ownership/i,
  );
  assert.equal(await readFile(join(workspace.source, "src/main.ts"), "utf8"), "export const answer = 42;\n");
});

test("a modified baseline manifest fails closed before exposing status", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  const manifest = JSON.parse(await readFile(workspace.manifestPath, "utf8")) as {
    totalBytes: number;
  };
  manifest.totalBytes += 1;
  await writeFile(workspace.manifestPath, JSON.stringify(manifest));
  await assert.rejects(projectWorkspaceStatus(workspace), /manifest is invalid/i);
});

test("Workbench data root inside the project fails before creating a copy", async (t) => {
  const { fixture, root } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const dataRoot = join(root, ".nomo");
  await mkdir(dataRoot);
  await assert.rejects(
    createProjectWorkspace({ projectRoot: root, dataRoot }),
    /must not overlap/i,
  );
});

test("composer follow-ups bind the current revision, including reverts and racing edits", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const workspace = await createProjectWorkspace({ projectRoot: root, dataRoot });
  const path = "src/main.ts";
  const original = join(root, path);
  const old = "export const answer = 42;";
  const next = "export const answer = 43;";
  const preview = await stageProjectLines(workspace, path, 1, 1, next);
  await stageProjectLines(workspace, path, 1, 1, next, preview.digest);
  const task = "Review the proposed project diff. Preserve unrelated edits.\n" +
    preview.diff.trimEnd() + "\nRequested change: Restore 42";
  const locate = () => locateProjectEdit(workspace, task, new AbortController().signal);
  await assert.rejects(locate(), /Cannot match/);
  await applyProjectWorkspaceChange(workspace, path, preview.digest);
  const target = await locate();
  assert.ok(target?.revision);
  assert.equal(target.statement, next);
  const revert = await stageProjectLines(workspace, path, 1, 1, old, undefined, target.revision);
  assert.equal(await readFile(original, "utf8"), next + "\n");
  await assert.rejects(stageProjectLines(workspace, path, 1, 1, old, preview.digest, target.revision), /changed/);
  const staged = await stageProjectLines(workspace, path, 1, 1, old, revert.digest, target.revision);
  const apply = () => applyProjectWorkspaceChange(workspace, path, staged.digest, staged.revision);
  await writeFile(original, "concurrent edit\n");
  await assert.rejects(apply(), /changed after review/);
  assert.equal(await readFile(original, "utf8"), "concurrent edit\n");
  await writeFile(original, next + "\n");
  assert.equal((await apply()).alreadyApplied, false);
  assert.equal((await apply()).alreadyApplied, true);
  assert.equal(await readFile(original, "utf8"), old + "\n");
});

test("linked composer ranges require all originals and independent, fresh consent", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const files = ["one.ts", "two.ts"];
  for (const file of files)
    await writeFile(join(root, file), "old\r\nmore\r\n");
  const workspace = await createProjectWorkspace({
    projectRoot: root,
    dataRoot,
  });
  const preview = [];
  for (const path of files)
    preview.push(
      await stageProjectLines(workspace, path, 1, 2, "first\nsecond\nthird"),
    );
  const task =
    "Review the proposed project diff. Preserve unrelated edits.\n" +
    preview.map((p) => p.diff).join("") +
    "Requested change: shorten both";
  const locate = () =>
    locateProjectEdit(workspace, task, new AbortController().signal);
  const target = await locate();
  assert.equal(target?.related?.[0]?.last, 2);
  const replacement = "changed\nagain";
  const ready = [];
  for (const path of files)
    ready.push(await stageProjectLines(workspace, path, 1, 2, replacement));
  await stageProjectLines(
    workspace,
    "one.ts",
    1,
    2,
    replacement,
    ready[0]!.digest,
  );
  await assert.rejects(locate(), /Cannot match/);
  await applyProjectWorkspaceChange(workspace, "one.ts", ready[0]!.digest);
  assert.equal(
    await readFile(join(root, "one.ts"), "utf8"),
    "changed\r\nagain\r\n",
  );
  assert.equal(await readFile(join(root, "two.ts"), "utf8"), "old\r\nmore\r\n");
  await writeFile(join(root, "two.ts"), "external\n");
  await assert.rejects(
    stageProjectLines(workspace, "two.ts", 1, 2, replacement, ready[1]!.digest),
    /changed after review/,
  );
  assert.equal(await readFile(join(root, "two.ts"), "utf8"), "external\n");
});

test("separated edits preserve distant CRLF gaps and stage once per file", async (t) => {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const path = "src/main.ts";
  const gap = "unchanged\r\n".repeat(110);
  await writeFile(join(root, path), "old\r\n" + gap + "tail\r\n");
  const workspace = await createProjectWorkspace({
    projectRoot: root,
    dataRoot,
  });
  const extras = [{ first: 112, last: 112, replacement: "last" }];
  const preview = await stageProjectLines(
    workspace,
    path,
    1,
    1,
    "first\nsecond",
    undefined,
    undefined,
    extras,
  );
  assert.match(preview.diff, /@@ -112,1 \+113,1 @@/);
  assert.doesNotMatch(preview.diff, /unchanged/);
  await assert.rejects(
    stageProjectLines(workspace, path, 1, 1, "first", undefined, undefined, [
      { first: 1, last: 2, replacement: "bad" },
    ]),
    /Overlapping/,
  );
  await assert.rejects(
    stageProjectLines(
      workspace,
      path,
      1,
      1,
      "first",
      preview.digest,
      undefined,
      extras,
    ),
    /changed/,
  );
  const actual = await stageProjectLines(
    workspace,
    path,
    1,
    1,
    "first",
    undefined,
    undefined,
    extras,
  );
  await stageProjectLines(
    workspace,
    path,
    1,
    1,
    "first",
    actual.digest,
    undefined,
    extras,
  );
  const reopened = await projectWorkspaceDiff(workspace, path);
  assert.equal(reopened.file.diff.replaceAll("\r", ""), actual.diff);
  await applyProjectWorkspaceChange(workspace, path, actual.digest);
  assert.equal(
    await readFile(join(root, path), "utf8"),
    "first\r\n" + gap + "last\r\n",
  );
});

async function batchFixture(t: TestContext) {
  const { fixture, root, dataRoot } = await gitProject(t);
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const files = ["one.ts", "two.ts"];
  for (const file of files) await writeFile(join(root, file), "old\r\n");
  const workspace = await createProjectWorkspace({
    projectRoot: root,
    dataRoot,
  });
  const edits: BatchEdit[] = [];
  for (const file of files)
    await stageProjectLines(
      workspace,
      file,
      1,
      1,
      "new",
      undefined,
      undefined,
      [],
      (edit) => edits.push(edit),
    );
  const readBoth = async (expected: string) => {
    for (const dir of [root, workspace.source])
      for (const path of files)
        assert.equal(await readFile(join(dir, path), "utf8"), expected);
  };
  return { workspace, edits, root, dataRoot, readBoth };
}

test("batch failure after both writes compensates originals and copies in reverse order", async (t) => {
  const { workspace, edits, readBoth } = await batchFixture(t);
  const calls: string[] = [];
  await assert.rejects(
    writeProjectBatch(workspace, edits, async (path) => {
      calls.push(path);
      if (calls.length === 2) throw new Error("ledger interrupted");
    }),
    /Batch rolled back/,
  );
  assert.deepEqual(calls, ["one.ts", "two.ts", "two.ts", "one.ts"]);
  await readBoth("old\r\n");
  assert.deepEqual((await projectWorkspaceStatus(workspace)).changes, []);
});

test("rollback never overwrites an external edit and reports incomplete recovery", async (t) => {
  const { workspace, edits, root } = await batchFixture(t);
  await assert.rejects(
    writeProjectBatch(workspace, edits, async (path) => {
      if (path === "one.ts") {
        await writeFile(join(root, path), "external");
        throw new Error("stop");
      }
    }),
    (err) => err instanceof BatchRollbackError && err.conflicts.length === 1,
  );
  assert.equal(await readFile(join(root, "one.ts"), "utf8"), "external");
  assert.equal(
    await readFile(join(workspace.source, "one.ts"), "utf8"),
    "old\r\n",
  );
  assert.equal(await readFile(join(root, "two.ts"), "utf8"), "old\r\n");
});

test("reverse preview is read only, failed undo compensates, successful undo restores and blocks replay", async (t) => {
  const { workspace, edits, readBoth } = await batchFixture(t);
  const ok = async () => {};
  const receipt = await writeProjectBatch(workspace, edits, ok);
  assert.ok(!JSON.stringify(receipt).includes("bytes"));
  const undo = await reverseProjectBatch(workspace, receipt);
  assert.match(undo.diff, /-new\r?\n\+old/);
  await readBoth("new\r\n");
  let first = true;
  await assert.rejects(
    writeProjectBatch(workspace, undo.edits, async () => {
      if (first) {
        first = false;
        throw new Error("fail undo");
      }
    }),
    /rolled back/,
  );
  await readBoth("new\r\n");
  await writeProjectBatch(workspace, undo.edits, ok);
  await readBoth("old\r\n");
  await assert.rejects(
    reverseProjectBatch(workspace, receipt),
    /changed outside/,
  );
});

test("stale second original, forged receipt and corrupt backup prevent the entire write", async (t) => {
  const { workspace, edits, root, readBoth } = await batchFixture(t);
  const ok = async () => {};
  await writeFile(join(root, "two.ts"), "other");
  await assert.rejects(
    writeProjectBatch(workspace, edits, ok),
    /changed outside/,
  );
  assert.equal(await readFile(join(root, "one.ts"), "utf8"), "old\r\n");
  await writeFile(join(root, "two.ts"), "old\r\n");
  const receipt = await writeProjectBatch(workspace, edits, ok);
  await assert.rejects(
    reverseProjectBatch(workspace, [{ ...receipt[0]!, path: "../bad" }]),
    /Invalid/,
  );
  const name =
    createHash("sha256").update(receipt[1]!.digest).digest("hex") + ".bak";
  await writeFile(join(workspace.backups, name), "tampered");
  await assert.rejects(reverseProjectBatch(workspace, receipt), /verification/);
  await readBoth("new\r\n");
});

test("failed Timeline receipt storage reverses even the last file", async (t) => {
  const { workspace, edits, readBoth } = await batchFixture(t);
  await assert.rejects(
    writeProjectBatch(
      workspace,
      edits,
      async () => {},
      () => {
        throw new Error("Timeline save failed");
      },
    ),
    /rolled back/,
  );
  await readBoth("old\r\n");
});

// Kill a real child while the workspace lock is held, bypassing catch/finally.
function crashDuringBatch(
  workspace: Parameters<typeof writeProjectBatch>[0],
  edits: BatchEdit[],
  after: number,
  committed = false,
) {
  const script = `
    import { readFileSync, writeSync } from "node:fs";
    import { writeProjectBatch } from ${JSON.stringify(new URL("./project-workspace.ts", import.meta.url).href)};
    const { workspace, edits } = JSON.parse(readFileSync(0,"utf8"));
    let files=0;
    await writeProjectBatch(workspace,edits.map(e=>({...e,bytes:Buffer.from(e.bytes)})),async()=>{
      if(++files===${after}) process.kill(process.pid,"SIGKILL");
    },(_,transaction)=>{
      if(${committed}){
        writeSync(1,transaction);process.kill(process.pid,"SIGKILL");
      }
    });
  `;
  const child = spawnSync(
    process.execPath,
    ["--input-type=module", "-e", script],
    {
      input: JSON.stringify({ workspace, edits }),
      encoding: "utf8",
      timeout: 10000,
    },
  );
  assert.equal(child.signal, "SIGKILL", child.stderr);
  assert.equal(child.error, undefined);
  return child.stdout;
}

test("reopening recovers a dead writer, and a second open leaves a committed batch intact", async (t) => {
  const { workspace, edits, root, dataRoot, readBoth } = await batchFixture(t);
  const reopen = () => createProjectWorkspace({ projectRoot: root, dataRoot });
  crashDuringBatch(workspace, edits, 1);
  assert.equal(await readFile(join(root, "one.ts"), "utf8"), "new\r\n");
  assert.equal(await readFile(join(root, "two.ts"), "utf8"), "old\r\n");
  await assert.rejects(
    deleteProjectWorkspace(dataRoot, workspace.rootDigest),
    /recovery/,
  );
  const restored = await reopen();
  await readBoth("old\r\n");
  const receipts = await writeProjectBatch(restored, edits, async () => {});
  await reopen();
  await readBoth("new\r\n");
  const reverse = await reverseProjectBatch(restored, receipts);
  crashDuringBatch(restored, reverse.edits, 2);
  await readBoth("old\r\n");
  await reopen();
  await readBoth("new\r\n");
  await writeProjectBatch(restored, reverse.edits, async () => {});
  await readBoth("old\r\n");
});

test("recovery preserves an external edit, keeps its journal and resumes after reconciliation", async (t) => {
  const { workspace, edits, root, dataRoot, readBoth } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 2);
  await writeFile(join(root, "one.ts"), "external");
  const reopen = () => createProjectWorkspace({ projectRoot: root, dataRoot });
  await assert.rejects(reopen(), /Rollback incomplete/);
  assert.equal(await readFile(join(root, "one.ts"), "utf8"), "external");
  assert.equal(await readFile(join(root, "two.ts"), "utf8"), "new\r\n");
  await writeFile(join(root, "one.ts"), "old\r\n");
  await reopen();
  await readBoth("old\r\n");
});

test("damaged receipt or backup stops recovery before the first restore", async (t) => {
  const { workspace, edits, root, dataRoot, readBoth } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 2);
  const reopen = () => createProjectWorkspace({ projectRoot: root, dataRoot });
  const journal = join(workspace.control, "pending-batch.json");
  const text = await readFile(journal, "utf8");
  assert.ok(!text.includes("old\\r") && !text.includes(root));
  await writeFile(journal, text.slice(0, -3));
  await assert.rejects(reopen());
  await readBoth("new\r\n");
  await writeFile(journal, text);
  const backup = join(
    workspace.backups,
    createHash("sha256").update(edits[0]!.digest).digest("hex") + ".bak",
  );
  await writeFile(backup, "damaged");
  await assert.rejects(reopen(), /verification/);
  await readBoth("new\r\n");
});

test("a persisted Timeline receipt closes the commit window before journal removal", async (t) => {
  const { workspace, edits, root, dataRoot, readBoth } = await batchFixture(t);
  const committed = crashDuringBatch(workspace, edits, 3, true);
  assert.match(committed, /^[0-9a-f]{32}$/);
  await createProjectWorkspace({
    projectRoot: root,
    dataRoot,
    hasBatchReceipt: (transaction) => transaction === committed,
  });
  await readBoth("new\r\n");
  await createProjectWorkspace({ projectRoot: root, dataRoot });
  await readBoth("new\r\n");
});

async function approveRecovery(root:string,dataRoot:string, operation:Promise<unknown>) {
  const result = await getConflict(operation);
  assert.match(result.review,/FINAL DIFF/);
  await createProjectWorkspace({ projectRoot:root,dataRoot,resolution:{preview:result.preview,choice:"commit"} });
}

async function getConflict(operation: Promise<unknown>) {
  try {
    await operation;
  } catch (error) {
    assert.ok(error instanceof RecoveryConflict);
    return error;
  }
  assert.fail("Expected conflict review");
}

test("recovery binds each side to reviewed content and remembers keep across reopening", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 2);
  const external = join(root, "two.ts"),
    other = join(root, "one.ts");
  await writeFile(external, "mine\n");
  await writeFile(other, "another\n");
  const reopen = (preview?: string, choice: "keep" | "restore" = "keep") =>
    createProjectWorkspace({
      projectRoot: root,
      dataRoot,
      ...(preview ? { resolution: { preview, choice } } : {}),
    });
  const first = await getConflict(reopen());
  assert.match(first.review, /2 remaining/);
  assert.match(first.review, /-mine/);
  assert.match(first.review, /\+old/);
  await writeFile(external, "mine again\n");
  const stale = await getConflict(reopen(first.preview, "restore"));
  assert.match(stale.review, /changed during review/);
  assert.notEqual(stale.preview, first.preview);
  assert.equal(await readFile(external, "utf8"), "mine again\n");
  const second = await getConflict(reopen(stale.preview));
  assert.match(second.review, /1 remaining/);
  assert.match(second.review, /another/);
  const resumed = await getConflict(reopen());
  assert.equal(resumed.preview, second.preview);
  await approveRecovery(root,dataRoot,reopen(resumed.preview, "restore"));
  assert.equal(await readFile(other, "utf8"), "old\r\n");
  assert.equal(await readFile(external, "utf8"), "mine again\n");
  await assert.rejects(
    stat(join(workspace.control, "pending-batch.json")),
    /ENOENT/,
  );
});

test("recovery distinguishes project copy and original and allows a missing original to be restored", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 1);
  const original = join(root, "one.ts"),
    copy = join(workspace.source, "one.ts");
  await unlink(original);
  await writeFile(copy, "private copy");
  const open = (preview?: string) =>
    createProjectWorkspace({
      projectRoot: root,
      dataRoot,
      ...(preview
        ? { resolution: { preview, choice: "restore" as const } }
        : {}),
    });
  const deleted = await getConflict(open());
  assert.match(deleted.review, /missing/);
  const remaining = await getConflict(open(deleted.preview));
  assert.match(remaining.review, /Workspace/);
  await assert.rejects(stat(original), /ENOENT/);
  assert.equal(await readFile(copy, "utf8"), "private copy");
  await approveRecovery(root,dataRoot,open(remaining.preview));
  assert.equal(await readFile(original,"utf8"),"old\r\n");
  assert.equal(await readFile(copy, "utf8"), "old\r\n");
});

test("recovery hides secrets and terminal controls, rejects symlinks, and can keep a deletion", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 1);
  const file = join(root, "one.ts");
  const open = (preview?: string) =>
    createProjectWorkspace({
      projectRoot: root,
      dataRoot,
      ...(preview ? { resolution: { preview, choice: "keep" as const } } : {}),
    });
  await writeFile(file, "password=do-not-show\n\x1b[31mcolor\u202e");
  const first = await getConflict(open());
  assert.doesNotMatch(first.review, /do-not-show|\x1b|\u202e/);
  await unlink(file);
  await symlink("two.ts", file);
  await assert.rejects(open(first.preview));
  await unlink(file);
  const missing = await getConflict(open());
  assert.notEqual(first.preview, missing.preview);
  await approveRecovery(root,dataRoot,open(missing.preview));
  await assert.rejects(stat(file), /ENOENT/);
});

test("a stale restore may not overwrite a later edit equal to the proposal", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 1);
  const target = join(root, "one.ts");
  await writeFile(target, "manual");
  const open = (preview?: string) =>
    createProjectWorkspace({
      projectRoot: root,
      dataRoot,
      ...(preview
        ? { resolution: { preview, choice: "restore" as const } }
        : {}),
    });
  const first = await getConflict(open());
  await writeFile(target, "new\r\n");
  const refreshed = await getConflict(open(first.preview));
  assert.notEqual(refreshed.preview, first.preview);
  assert.equal(await readFile(target, "utf8"), "new\r\n");
  await approveRecovery(root,dataRoot,open(refreshed.preview));
  assert.equal(await readFile(target, "utf8"), "old\r\n");
});

test("recovery stages separated blocks, invalidates stale decisions and preserves exact bytes", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 2);
  const target = join(root, "two.ts");
  const reopen = (preview?: string, choice: "keep" | "restore" | "previous" | "next" | "commit" = "keep") =>
    createProjectWorkspace({
      projectRoot: root, dataRoot,
      ...(preview ? { resolution: { preview, choice } } : {}),
    });
  const mine = "first\nsecond\nold\r\nlast";
  await writeFile(target, mine);
  const first = await getConflict(reopen());
  assert.match(first.review, /BLOCK 1 \/ 2/);
  assert.doesNotMatch(first.review, /-last/);
  const second = await getConflict(reopen(first.preview, "restore"));
  assert.match(second.review, /BLOCK 2 \/ 2/);
  assert.equal(await readFile(target, "utf8"), mine);
  const resumed = await getConflict(reopen());
  assert.equal(resumed.preview, second.preview);
  assert.match(resumed.review, /Keep 0 +Restore 1/);
  const replay = await getConflict(reopen(first.preview, "keep"));
  assert.equal(replay.preview, second.preview);
  await writeFile(target, mine+"!");
  const fresh = await getConflict(reopen(second.preview));
  assert.match(fresh.review, /changed during review/);
  assert.match(fresh.review, /BLOCK 1 \/ 2/);
  const final = await getConflict(reopen(fresh.preview, "restore"));
  const result = await getConflict(reopen(final.preview, "keep"));
  assert.match(result.review, /FINAL DIFF/);
  assert.match(result.review, /-first/);
  assert.doesNotMatch(result.review, /-last/);
  assert.equal((await getConflict(reopen())).preview, result.preview);
  const last = await getConflict(reopen(result.preview, "previous"));
  const back = await getConflict(reopen(last.preview, "previous"));
  assert.match(back.review, /Saved: Restore/);
  const changed = await getConflict(reopen(back.preview, "keep"));
  const allKept = await getConflict(reopen(changed.preview, "next"));
  assert.match(allKept.review, /No changes/);
  assert.equal(await readFile(target,"utf8"),mine+"!");
  const again = await getConflict(reopen(allKept.preview, "previous"));
  const earlier = await getConflict(reopen(again.preview, "previous"));
  const edited = await getConflict(reopen(earlier.preview, "restore"));
  const ready = await getConflict(reopen(edited.preview, "next"));
  await reopen(ready.preview, "commit");
  await reopen();
  assert.equal(await readFile(target, "utf8"), "old\r\nlast!");
});

test("reopening invalidates saved choices even when the file now matches the interrupted proposal", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 2);
  const target = join(root, "two.ts");
  const open = () => createProjectWorkspace({ projectRoot: root, dataRoot });
  const mine = "first\nold\r\nlast";
  await writeFile(target, mine);
  const first = await getConflict(open());
  await getConflict(createProjectWorkspace({
    projectRoot: root, dataRoot,
    resolution: { preview: first.preview, choice: "keep" },
  }));
  await writeFile(target, "new\r\n");
  assert.match((await getConflict(open())).review, /changed during review/);
  await getConflict(open());
  assert.equal(await readFile(target, "utf8"), "new\r\n");
  await writeFile(target, mine);
  assert.match((await getConflict(open())).review, /BLOCK 1 \/ 2/);
});

test("recovery requires the result preview and rejects a commit after external drift", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 2);
  const target = join(root, "two.ts");
  const mine = "first\nold\r\nlast";
  await writeFile(target, mine);
  const open = (preview?: string, choice: "restore" | "commit" = "restore") =>
    createProjectWorkspace({
      projectRoot: root, dataRoot,
      ...(preview ? { resolution: { preview, choice } } : {}),
    });
  const first = await getConflict(open());
  await assert.rejects(open(first.preview, "commit"), /complete result preview/);
  const second = await getConflict(open(first.preview));
  const result = await getConflict(open(second.preview));
  assert.match(result.review, /@@ -3,1 \+1,0 @@/);
  assert.equal(await readFile(target, "utf8"), mine);
  await writeFile(target, mine + "!");
  const changed = await getConflict(open(result.preview, "commit"));
  assert.match(changed.review, /changed during review/);
  assert.equal(await readFile(target, "utf8"), mine + "!");
});

test("batch review navigates both ways and invalidates the entire approval on drift", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 2);
  const a = join(root,"one.ts"), b = join(root,"two.ts");
  await writeFile(a,"local one");
  await writeFile(b,"local two");
  const open = (preview?:string,choice:"fileNext"|"fileBack"|"restore"|"keep"|"commit"="restore") =>
    createProjectWorkspace({projectRoot:root,dataRoot,...(preview?{resolution:{preview,choice}}:{})});
  const first = await getConflict(open());
  const next = await getConflict(open(first.preview,"fileNext"));
  assert.match(next.review,/-local one/);
  assert.equal((await getConflict(open())).preview,next.preview);
  const back = await getConflict(open(next.preview,"fileBack"));
  assert.match(back.review,/-local two/);
  const second = await getConflict(open(back.preview));
  const result = await getConflict(open(second.preview));
  assert.match(result.review,/-local one/);
  assert.match(result.review,/-local two/);
  assert.equal(await readFile(a,"utf8"),"local one");
  assert.equal(await readFile(b,"utf8"),"local two");
  await writeFile(a,"changed");
  const stale = await getConflict(open(result.preview,"commit"));
  assert.match(stale.review,/changed during review/);
  assert.equal(await readFile(b,"utf8"),"local two");
  const ready = await getConflict(open(stale.preview,"keep"));
  await open(ready.preview,"commit");
  assert.equal(await readFile(a,"utf8"),"changed");
  assert.equal(await readFile(b,"utf8"),"old\r\n");
});

test("Timeline reverses recovery per side, including deletion, and compensates failed persistence", async (t) => {
  const { workspace, edits, root, dataRoot } = await batchFixture(t);
  crashDuringBatch(workspace, edits, 1);
  const original = join(root, "one.ts");
  const copy = join(workspace.source, "one.ts");
  await unlink(original);
  await writeFile(copy, "private\npassword=do-not-show\n");
  const open = (preview?: string) =>
    createProjectWorkspace({
      projectRoot: root,
      dataRoot,
      ...(preview
        ? { resolution: { preview, choice: "restore" as const } }
        : {}),
    });
  const first = await getConflict(open());
  const second = await getConflict(open(first.preview));
  const result = await getConflict(open(second.preview));
  const resolution = { preview: result.preview, choice: "commit" as const };
  await assert.rejects(
    createProjectWorkspace({
      projectRoot: root,
      dataRoot,
      resolution,
      onRecovery() {
        throw new Error("Timeline unavailable");
      },
    }),
    /Timeline unavailable/,
  );
  await assert.rejects(stat(original), /ENOENT/);
  assert.match(await readFile(copy, "utf8"), /private/);
  let rows: import("./project-workspace.ts").BatchReceipt[] = [];
  await createProjectWorkspace({
    projectRoot: root,
    dataRoot,
    resolution,
    onRecovery(digest, _, receipts) {
      assert.equal(digest, workspace.rootDigest);
      rows = receipts;
    },
  });
  assert.equal(rows.length, 2);
  const undo = await reverseProjectBatch(workspace, rows);
  assert.match(undo.diff, /DELETE/);
  assert.doesNotMatch(undo.diff, /do-not-show/);
  await writeFile(copy, "drift");
  await assert.rejects(
    writeProjectBatch(workspace, undo.edits, async () => {}),
    /changed outside/,
  );
  assert.equal(await readFile(original, "utf8"), "old\r\n");
  await writeFile(copy, "old\r\n");
  await assert.rejects(
    writeProjectBatch(
      workspace,
      undo.edits,
      async () => {},
      () => {
        throw new Error("persist");
      },
    ),
    BatchRollbackError,
  );
  assert.equal(await readFile(original, "utf8"), "old\r\n");
  assert.equal(await readFile(copy, "utf8"), "old\r\n");
  crashDuringBatch(workspace, undo.edits, 1);
  await open();
  assert.equal(await readFile(original, "utf8"), "old\r\n");
  await writeProjectBatch(workspace, undo.edits, async () => {});
  await assert.rejects(stat(original), /ENOENT/);
  assert.equal(await readFile(copy, "utf8"), "private\npassword=do-not-show\n");
  await assert.rejects(reverseProjectBatch(workspace, rows), /changed outside/);
});

test("Neovim history retains both images after undo and Git excludes protected files", async (t) => {
  const { workspace, edits, root } = await batchFixture(t);
  const { editorHistory, editorSource } =
    await import("./project-workspace.ts");
  const { gitReview } = await import("./project-editor.ts");
  execFileSync("git", ["commit", "-qm", "fixture"], { cwd: root });
  const files = await gitReview(workspace);
  const log = files.map((f) => f.draft.toString()).join("");
  assert.match(log, /answer = 42/);
  assert.doesNotMatch(log, /tracked-secret|private-key|key-material/);
  const receipts = await writeProjectBatch(workspace, edits, async () => {});
  const undo = await reverseProjectBatch(workspace, receipts);
  await writeProjectBatch(workspace, undo.edits, async () => {});
  const images = await editorHistory(workspace, receipts);
  assert.equal(images.length, 2);
  assert.equal(images[0]!.base.toString(), "old\r\n");
  assert.equal(images[0]!.draft.toString(), "new\r\n");
  await writeFile(join(root, "one.ts"), "external");
  await assert.rejects(editorSource(workspace, edits[0]!), /changed outside/);
  await assert.rejects(
    editorHistory(workspace, [{ ...receipts[0]!, path: "../outside" }]),
    /Invalid/,
  );
});
