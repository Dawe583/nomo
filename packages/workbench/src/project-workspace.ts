/**
 * The sandbox gets a disposable copy so commands cannot read or write the host
 * project directly; control metadata stays outside the bind mount.
 */
import { spawn, execFileSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { constants, type Stats } from "node:fs";
import {
  chmod,
  lstat,
  mkdir,
  link,
  mkdtemp,
  open,
  readFile,
  realpath,
  rename,
  rm,
  stat,
  readdir,
  type FileHandle,
} from "node:fs/promises";
import { homedir, hostname } from "node:os";
import {
  basename,
  dirname,
  isAbsolute,
  join,
  relative,
  resolve,
  sep,
} from "node:path";
import { dataDir } from "../../ledger/src/paths.ts";
import { projectLocator } from "./project-suggestion.ts";
import { shareRedactSecrets } from "./share-redaction.ts";
import { canonicalProjectRoot } from "./project-sandbox.ts";

export const PROJECT_WORKSPACE_LIMITS = {
  files: 100_000,
  fileBytes: 32 * 1024 * 1024,
  totalBytes: 1024 * 1024 * 1024,
} as const;

export type ProjectWorkspaceManifestFile = {
  readonly path: string;
  readonly sha256: string;
  readonly size: number;
  readonly mode: number;
};

export type ProjectWorkspaceManifest = {
  readonly version: 1;
  readonly rootDigest: string;
  readonly displayName: string;
  readonly fileCount: number;
  readonly totalBytes: number;
  readonly files: readonly ProjectWorkspaceManifestFile[];
};

export type ProjectWorkspace = {
  readonly root: string;
  readonly rootDigest: string;
  readonly displayName: string;
  readonly directory: string;
  readonly source: string;
  readonly control: string;
  readonly ownerPath: string;
  readonly manifestPath: string;
  readonly backups: string;
  readonly manifest: ProjectWorkspaceManifest;
  readonly baseline: string;
};
type ProjectWorkspaceLock = {
  readonly path: string;
  readonly content: string;
  readonly handle: FileHandle;
  readonly identity: Stats;
};
export type ProjectWorkspaceChange = {
  readonly path: string;
  readonly operation: "add" | "update" | "delete";
  readonly beforeHash: string | null;
  readonly afterHash: string | null;
  readonly digest: string;
};
export type ProjectWorkspaceStatus = {
  readonly added: number;
  readonly modified: number;
  readonly deleted: number;
  readonly changes: readonly ProjectWorkspaceChange[];
};
/** The signed-ledger workspace that owns direct operator apply evidence for
 * one project root. One chain per root, so a record names the project it
 * changed without putting the root digest in a filename. */
export const projectWorkspaceLedgerName = (rootDigest: string): string =>
  `project-${rootDigest.replace(/^sha256:/, "")}`;

export class ProjectWorkspaceConflictError extends Error {
  readonly code = "PROJECT_WORKSPACE_CONFLICT";
  constructor(message: string) {
    super(message);
    this.name = "ProjectWorkspaceConflictError";
  }
}
export type ProjectWorkspaceCatalogEntry = {
  readonly rootDigest: string;
  readonly displayName: string;
  readonly fileCount: number;
  readonly totalBytes: number;
  readonly hasChanges: boolean;
  readonly requiresConfirmation: true;
};

export class ProjectWorkspaceLimitError extends Error {
  readonly code = "PROJECT_WORKSPACE_LIMIT";
  constructor(message: string) {
    super(message);
    this.name = "ProjectWorkspaceLimitError";
  }
}
export function isAllowedProjectWorkspacePath(path: string): boolean {
  return path.length <= 4096 && isValidRelativePath(path) && !isProtectedProjectPath(path);
}

export const PROJECT_CHANGES_TOOL = {
  name: "nomo_project_changes",
  description: "Read-only status or one-file diff for the explicitly approved filtered project copy.",
  inputSchema: {
    type: "object",
    oneOf: [
      {
        type: "object",
        properties: { operation: { type: "string", const: "status" } },
        required: ["operation"],
        additionalProperties: false,
      },
      {
        type: "object",
        properties: {
          operation: { type: "string", const: "diff" },
          path: { type: "string" },
        },
        required: ["operation", "path"],
        additionalProperties: false,
      },
    ],
  },
} as const;

export function assertProjectWorkspaceLimits(
  fileCount: number,
  fileBytes: number,
  totalBytes: number,
): void {
  if (
    !Number.isSafeInteger(fileCount) ||
    !Number.isSafeInteger(fileBytes) ||
    !Number.isSafeInteger(totalBytes) ||
    fileCount < 0 ||
    fileBytes < 0 ||
    totalBytes < 0
  ) throw new Error("Project workspace sizes must be non-negative safe integers.");
  if (fileCount > PROJECT_WORKSPACE_LIMITS.files)
    throw new ProjectWorkspaceLimitError("Project contains too many permitted files.");
  if (fileBytes > PROJECT_WORKSPACE_LIMITS.fileBytes)
    throw new ProjectWorkspaceLimitError("Project file exceeds the per-file limit.");
  if (totalBytes > PROJECT_WORKSPACE_LIMITS.totalBytes)
    throw new ProjectWorkspaceLimitError("Project exceeds the total workspace size limit.");
}
const VCS_DIRECTORIES: Readonly<Record<string, true>> = {
  ".git": true,
  ".hg": true,
  ".svn": true,
  ".bzr": true,
  "_darcs": true,
};
const BUILD_DIRECTORIES: Readonly<Record<string, true>> = {
  "node_modules": true,
  ".next": true,
  "dist": true,
  "build": true,
  "target": true,
  ".cache": true,
  "coverage": true,
};
const SECRET_EXTENSIONS: Readonly<Record<string, true>> = {
  ".pem": true,
  ".key": true,
  ".p12": true,
  ".pfx": true,
  ".jks": true,
  ".keystore": true,
  ".token": true,
  ".secret": true,
};
const CONTROL_METADATA_VERSION = 1;
const gitPathDecoder = new TextDecoder("utf-8", { fatal: true });

export async function createProjectWorkspace(input: {
  readonly projectRoot: string;
  readonly dataRoot: string;
  readonly resolution?: RecoveryDecision;
  readonly onRecovery?: RecoveryRecorder;
  readonly hasBatchReceipt?: (transaction: string) => boolean;
}): Promise<ProjectWorkspace> {
  const root = await canonicalProjectRoot(input.projectRoot);
  const rootDigest = `sha256:${createHash("sha256").update(root).digest("hex")}`;
  const displayName = basename(root);
  const dataRoot = await ensureDataRoot(input.dataRoot);
  if (isWithin(root, dataRoot) || isWithin(dataRoot, root))
    throw new Error("Project and Workbench data roots must not overlap.");
  const workspacesRoot = join(dataRoot, "project-workspaces");
  await mkdir(workspacesRoot, { recursive: true, mode: 0o700 });
  const workspaceRoot = await realpath(workspacesRoot);
  if (workspaceRoot !== workspacesRoot)
    throw new Error("Project workspace storage must not be a symlink.");
  if (process.platform !== "win32") await chmod(workspacesRoot, 0o700);
  const hex = rootDigest.slice("sha256:".length);
  const directory = join(workspacesRoot, hex);

  const lockPath = join(workspacesRoot, `.${hex}.lock`);
  const lock = await acquireProjectWorkspaceLock(lockPath);
  let staging: string | undefined;
  try {
    if (await exists(directory)) {
      const current = await loadProjectWorkspace(root, directory, rootDigest);
      await recoverPendingBatch(current, input.hasBatchReceipt, input.resolution, input.onRecovery);
      return current;
    }
    const rootStat = await stat(root);
    const paths = await listGitPaths(root);
    if (paths.length > PROJECT_WORKSPACE_LIMITS.files)
      throw new ProjectWorkspaceLimitError("Project contains too many Git entries.");
    staging = await mkdtemp(join(workspacesRoot, `.${hex}.`));
    const source = join(staging, "source");
    const control = join(staging, "control");
    const backups = join(control, "backups");
    const baseline = join(control, "baseline");
    await mkdir(source, { mode: 0o700 });
    await mkdir(control, { mode: 0o700 });
    await mkdir(backups, { mode: 0o700 });
    await mkdir(baseline, { mode: 0o700 });

    const files: ProjectWorkspaceManifestFile[] = [];
    let totalBytes = 0;
    for (const path of paths) {
      if (isProtectedProjectPath(path)) continue;
      const sourceFile = await readRegularProjectFile(root, path, rootStat.dev);
      if (!sourceFile) continue;
      const nextTotalBytes = totalBytes + sourceFile.bytes.length;
      assertProjectWorkspaceLimits(files.length + 1, sourceFile.bytes.length, nextTotalBytes);
      totalBytes = nextTotalBytes;
      const destination = join(source, ...path.split("/"));
      const destinationDirectory = join(destination, "..");
      await mkdir(destinationDirectory, { recursive: true, mode: 0o700 });
      const handle = await open(destination, "wx", 0o600);
      try {
        await handle.writeFile(sourceFile.bytes);
        await handle.sync();
      } finally {
        await handle.close();
      }
      const baselineFile = join(baseline, ...path.split("/"));
      await mkdir(join(baselineFile, ".."), { recursive: true, mode: 0o700 });
      await writePrivateBytes(baselineFile, sourceFile.bytes);
      files.push({
        path,
        sha256: hash(sourceFile.bytes),
        size: sourceFile.bytes.length,
        mode: sourceFile.mode,
      });
    }

    const manifest: ProjectWorkspaceManifest = {
      version: 1,
      rootDigest,
      displayName,
      fileCount: files.length,
      totalBytes,
      files,
    };
    const manifestPath = join(control, "manifest.json");
    const ownerPath = join(control, "owner.json");
    await writePrivateFile(manifestPath, JSON.stringify(manifest));
    await writePrivateFile(
      ownerPath,
      JSON.stringify({ version: CONTROL_METADATA_VERSION, rootDigest }),
    );
    await rename(staging, directory);
    staging = undefined;
    return loadProjectWorkspace(root, directory, rootDigest);
  } catch (error) {
    if (staging) await rm(staging, { recursive: true, force: true });
    if ((error as NodeJS.ErrnoException).code === "EEXIST" && await exists(directory)) {
      const current = await loadProjectWorkspace(root, directory, rootDigest);
      await recoverPendingBatch(current, input.hasBatchReceipt, input.resolution, input.onRecovery);
      return current;
    }
    throw error;
  } finally {
    await releaseProjectWorkspaceLock(lock);
  }
}

export async function withProjectWorkspaceLock<T>(
  workspace: ProjectWorkspace,
  operation: (workspace: ProjectWorkspace) => Promise<T>,
): Promise<T> {
  const root = await canonicalProjectRoot(workspace.root);
  const rootDigest = `sha256:${createHash("sha256").update(root).digest("hex")}`;
  const hex = rootDigest.slice("sha256:".length);
  const directory = resolve(workspace.directory);
  if (
    root !== workspace.root ||
    rootDigest !== workspace.rootDigest ||
    basename(directory) !== hex
  ) throw new ProjectWorkspaceConflictError("Confirmed project workspace changed.");
  const parent = await realpath(dirname(directory));
  if (join(parent, hex) !== directory)
    throw new Error("Project workspace directory is not canonical.");
  const lock = await acquireProjectWorkspaceLock(join(parent, `.${hex}.lock`));
  try {
    const current = await loadProjectWorkspace(root, directory, rootDigest);
    await recoverPendingBatch(current);
    return await operation(current);
  } finally {
    await releaseProjectWorkspaceLock(lock);
  }
}

export async function projectWorkspaceStatus(
  workspace: ProjectWorkspace,
): Promise<ProjectWorkspaceStatus> {
  return withProjectWorkspaceLock(workspace, collectProjectWorkspaceStatus);
}

export async function listProjectWorkspaces(
  dataRoot: string,
): Promise<readonly ProjectWorkspaceCatalogEntry[]> {
  const root = await ensureDataRoot(dataRoot);
  const workspacesRoot = join(root, "project-workspaces");
  if (!await exists(workspacesRoot)) return [];
  const canonical = await realpath(workspacesRoot);
  if (canonical !== workspacesRoot)
    throw new Error("Project workspace storage must not be a symlink.");
  if (process.platform !== "win32") await chmod(workspacesRoot, 0o700);
  const entries: ProjectWorkspaceCatalogEntry[] = [];
  for (const entry of await readdir(workspacesRoot, { withFileTypes: true })) {
    if (!/^[a-f0-9]{64}$/.test(entry.name)) continue;
    if (!entry.isDirectory())
      throw new Error("Saved project workspace directory is invalid.");
    const rootDigest = `sha256:${entry.name}`;
    const directory = join(workspacesRoot, entry.name);
    const lock = await acquireProjectWorkspaceLock(
      join(workspacesRoot, `.${entry.name}.lock`),
    );
    try {
      const workspace = await loadProjectWorkspace("", directory, rootDigest);
      const status = await collectProjectWorkspaceStatus(workspace);
      entries.push({
        rootDigest,
        displayName: workspace.displayName,
        fileCount: workspace.manifest.fileCount,
        totalBytes: workspace.manifest.totalBytes,
        hasChanges: status.changes.length > 0,
        requiresConfirmation: true,
      });
    } finally {
      await releaseProjectWorkspaceLock(lock);
    }
  }
  return entries.sort((left, right) =>
    left.displayName.localeCompare(right.displayName) ||
    left.rootDigest.localeCompare(right.rootDigest),
  );
}

export async function deleteProjectWorkspace(
  dataRoot: string,
  rootDigest: string,
): Promise<void> {
  const match = /^sha256:([a-f0-9]{64})$/.exec(rootDigest);
  if (!match) throw new Error("Project workspace digest is invalid.");
  const root = await ensureDataRoot(dataRoot);
  const workspacesRoot = join(root, "project-workspaces");
  if (!await exists(workspacesRoot))
    throw new Error("Saved project workspace does not exist.");
  const canonical = await realpath(workspacesRoot);
  if (canonical !== workspacesRoot)
    throw new Error("Project workspace storage must not be a symlink.");
  const directory = join(workspacesRoot, match[1]!);
  const lock = await acquireProjectWorkspaceLock(
    join(workspacesRoot, `.${match[1]}.lock`),
  );
  try {
    const current = await loadProjectWorkspace("", directory, rootDigest);
    if (await exists(join(current.control, pendingBatch)))
      throw new Error("Reopen the original project for recovery before deleting its workspace.");
    await rm(directory, { recursive: true });
  } finally {
    await releaseProjectWorkspaceLock(lock);
  }
}

export async function projectWorkspaceDiff(
  workspace: ProjectWorkspace,
  path: string,
  maxBytes = 32_768,
  capture?: (file:import("./project-editor.ts").EditorFile)=>void,
): Promise<{ readonly digest: string; readonly file: ProjectWorkspaceChange & { readonly diff: string } }> {
  return withProjectWorkspaceLock(workspace, async (current) => {
    if (!isValidRelativePath(path) || isProtectedProjectPath(path))
      throw new Error("Project diff path is not permitted.");
    const status = await collectProjectWorkspaceStatus(current);
    const change = status.changes.find((item) => item.path === path);
    if (!change) throw new ProjectWorkspaceConflictError("Project file has no pending change.");
    const baseline = current.manifest.files.find((file) => file.path === path);
    const baselineRoot = await stat(current.baseline);
    const before = baseline
      ? await readRegularProjectFile(current.baseline, path, baselineRoot.dev)
      : undefined;
    if (baseline && (!before || hash(before.bytes) !== baseline.sha256))
      throw new Error("Project workspace baseline failed verification.");
    const sourceRoot = await stat(current.source);
    const after = change.operation === "delete"
      ? undefined
      : await readRegularProjectFile(current.source, path, sourceRoot.dev);
    if (change.operation !== "delete" && !after)
      throw new ProjectWorkspaceConflictError("Project file changed while its diff was read.");
    const diff = unifiedProjectDiff(path, before?.bytes ?? Buffer.alloc(0), after?.bytes ?? Buffer.alloc(0), maxBytes);
    capture?.({path,base:before?.bytes??Buffer.alloc(0),draft:after?.bytes??Buffer.alloc(0)});
    return { digest: change.digest, file: { ...change, diff } };
  });
}

/** Search the approved manifest only. Reuse its filters and reader instead
 * of trusting a path supplied in a prompt, or scanning the original checkout. */
export async function locateProjectEdit(workspace: ProjectWorkspace, task: string, signal: AbortSignal) {
  return withProjectWorkspaceLock(workspace, async (current) => {
    const root = await lstat(current.source);
    if (!root.isDirectory() || root.isSymbolicLink())
      throw new Error("Project workspace source is invalid.");
    const search = projectLocator(task);
    const files=current.manifest.files.filter(f =>
      f.size <= 512*1024 && isAllowedProjectWorkspacePath(f.path) &&
      !/[\x00-\x1f\x7f]/.test(f.path) &&
      !/(^|\/)(?:\.|vendor\/|third.party\/|generated\/)|(?:\.min|\.generated|\.bundle)\.|lock\.(json|ya?ml)$|(?:^|\/)(?:credentials|secrets?|tokens?|passwords?|auth)\./i.test(f.path) &&
      /\.(?:[mc]?[jt]sx?|rs|py|rb|php|go|kt|java|swift|scala|[ch](?:pp)?|cs|css|scss|vue|svelte|html?|sh|sql|md|json|ya?ml|toml)$/i.test(f.path)
    );
    const query=task.toLowerCase();
    const priority=(path:string)=>query.includes(path.toLowerCase().split("/").at(-1)!) ? 0
      : /(^|\/)(?:src|lib|app|cli)\//.test(path) ? 1
      : /(?:\.test\.|\.spec\.|^test|^docs)/.test(path) ? 3 : 2;
    files.sort((a,b)=>priority(a.path)-priority(b.path));
    let bytes=0;
    const candidates = search.reviewPaths ? files.filter(entry => search.reviewPaths!.has(entry.path)) : files.slice(0,2000);
    for (const entry of candidates) {
      signal.throwIfAborted();
      let revision: string | undefined;
      bytes+=entry.size;
      if (bytes>16*1024*1024) break;
      const file=await readRegularProjectFile(current.source,entry.path,root.dev);
      if (!file || file.bytes.length > 512*1024 || file.bytes.includes(0)) continue;
      const sha = hash(file.bytes);
      if (sha !== entry.sha256) {
        // Only revisit a reviewed file when the copy and original agree.
        if (!search.reviewPaths?.has(entry.path)) continue;
        const source = await readOriginalProjectFile(current.root, entry.path);
        if (!source || hash(source.bytes) !== sha) continue;
        revision = sha;
      }
      if (!Buffer.from(file.bytes.toString("utf8")).equals(file.bytes)) continue;
      search.add(entry.path,file.bytes.toString("utf8"),revision);
    }
    const hit=search.best();
    if (!hit) return undefined;
    if ([hit.path,hit.before,hit.statement,hit.after,...(hit.related ?? []).flatMap(p=>[p.path,p.statement ?? ""])].some(line=>shareRedactSecrets(line)!==line))
      throw new Error("Sensitive excerpt withheld. Narrow the request to another part of the project.");
    return hit;
  });
}

/** Preview an operator-selected replacement without writing. Only the exact
 * confirmed diff may enter the filtered copy. The normal audited apply still
 * verifies the original, creates its backup and commits the source write. */
export async function stageProjectLines(
  workspace: ProjectWorkspace,
  path: string,
  start: number,
  end: number,
  replacement: string,
  confirmedDigest?: string,
  revision?: string,
  extra: readonly {first:number; last:number; replacement:string}[] = [],
  prepare?: (edit:BatchEdit)=>void,
): Promise<{ digest: string; diff: string; revision?: string }> {
  if (
    !isAllowedProjectWorkspacePath(path) ||
    !Number.isSafeInteger(start) ||
    !Number.isSafeInteger(end) ||
    start < 1 ||
    end < start
  )
    throw new Error("Use /stage path:first-last with positive line numbers.");
  if (
    !replacement.trim() ||
    Buffer.byteLength(replacement) > 16384 ||
    replacement.includes("\0")
  )
    throw new Error("Expected a text replacement up to 16 KiB.");
  return withProjectWorkspaceLock(workspace, async (current) => {
    const baseline = current.manifest.files.find((item) => item.path === path);
    if (!baseline)
      throw new Error("Choose an existing file in the confirmed project.");
    const root = await lstat(current.source);
    if (!root.isDirectory() || root.isSymbolicLink())
      throw new Error("Project workspace source is invalid.");
    const file = await readRegularProjectFile(current.source, path, root.dev);
    const beforeHash = revision ?? baseline.sha256;
    if (!file || hash(file.bytes) !== beforeHash)
      throw new ProjectWorkspaceConflictError(
        "File already has edits. Review with /changes.",
      );
    const original = new TextDecoder("utf-8", {
      fatal: true,
      ignoreBOM: true,
    }).decode(file.bytes);
    if (original.includes("\0")) throw new Error("Choose a text file.");
    const newline = original.includes("\r\n") ? "\r\n" : "\n";
    const lines = original.split(newline);
    const edits = [{ first: start, last: end, replacement }, ...extra];
    const hunks = ["--- a/" + path, "+++ b/" + path];
    let previous = 0,
      offset = 0,
      size = 0;
    for (const edit of edits) {
      const { first, last, replacement: value } = edit;
      size += Buffer.byteLength(value);
      if (
        !Number.isSafeInteger(first) ||
        !Number.isSafeInteger(last) ||
        first <= previous ||
        last < first ||
        last + offset > lines.length - Number(original.endsWith(newline))
      )
        throw new Error("Overlapping range or line range is outside the file.");
      if (!value.trim() || value.includes("\0") || size > 16384)
        throw new Error("Expected text replacements up to 16 KiB per file.");
      const at = first - 1 + offset;
      const removed = last - first + 1;
      const indent =
        first === last && !/[\r\n]/.test(value) && !/^[ \t]/.test(value)
          ? (lines[at]!.match(/^[ \t]*/)?.[0] ?? "")
          : "";
      const added = (indent + value).split(/\r?\n/);
      const old = lines.splice(at, removed, ...added);
      if (extra.length && old.join("\n") !== added.join("\n")) {
        hunks.push(
          "@@ -" +
            first +
            "," +
            removed +
            " +" +
            (at + 1) +
            "," +
            added.length +
            " @@",
          ...old.map((row) => "-" + row),
          ...added.map((row) => "+" + row),
        );
      }
      offset += added.length - removed;
      previous = last;
    }
    const bytes = Buffer.from(lines.join(newline));
    if (bytes.equals(file.bytes))
      throw new Error("The proposed replacement is identical.");
    assertProjectWorkspaceLimits(
      current.manifest.fileCount,
      bytes.length,
      current.manifest.totalBytes - baseline.size + bytes.length,
    );
    const diff = extra.length ? hunks.join("\n")+"\n" : unifiedProjectDiff(path, file.bytes, bytes, 32768);
    if (Buffer.byteLength(diff)>32768) throw new Error("Project diff exceeds the output limit.");
    const digest = changeDigest(
      current.rootDigest,
      path,
      "update",
      beforeHash,
      hash(bytes),
    );
    if (confirmedDigest !== undefined && digest !== confirmedDigest)
      throw new ProjectWorkspaceConflictError(
        "Proposal changed. Review again.",
      );
    const originalFile = await readOriginalProjectFile(current.root, path);
    if (!originalFile || hash(originalFile.bytes) !== beforeHash)
      throw new ProjectWorkspaceConflictError(
        "Original project file changed after review.",
      );
    if (confirmedDigest === undefined) {
      prepare?.({path,digest,beforeHash,afterHash:hash(bytes),bytes});
      return { digest, diff };
    }
    const target = join(current.source, path);
    const tmp = join(
      current.source,
      ".nomo-" + randomBytes(16).toString("hex") + ".tmp",
    );
    try {
      await writePrivateBytes(tmp, bytes);
      await chmod(tmp, file.mode);
      await rename(tmp, target);
      return revision ? { digest, diff, revision } : { digest, diff };
    } finally {
      await rm(tmp, { force: true });
    }
  });
}

type RecoveryRecorder = (
  rootDigest: string,
  transaction: string,
  receipts: BatchReceipt[],
  owner?: string,
) => void;
export type BatchReceipt = {
  side?: "original" | "workspace";
  path: string;
  beforeHash: string;
  afterHash: string;
  digest: string;
};
export type BatchEdit = BatchReceipt & { bytes: Buffer };

// Scoped receipts are used only for recovery. A recreated file has no preimage.
function receiptDigest(
  current: ProjectWorkspace,
  row: Omit<BatchReceipt, "digest">,
) {
  const { path, side, beforeHash, afterHash } = row;
  const digest = changeDigest(
    current.rootDigest,
    path,
    beforeHash === "missing"
      ? "add"
      : afterHash === "missing"
        ? "delete"
        : "update",
    beforeHash === "missing" ? null : beforeHash,
    afterHash === "missing" ? null : afterHash,
  );
  return side ? hash(Buffer.from(side + ":" + digest)) : digest;
}
function receiptRoots(current: ProjectWorkspace, row: BatchReceipt) {
  return row.side === "original"
    ? [current.root]
    : row.side === "workspace"
      ? [current.source]
      : [current.source, current.root];
}
function checkReceipt(
  current: ProjectWorkspace,
  row: BatchReceipt,
  reverse = false,
) {
  if (
    !row ||
    typeof row.path !== "string" ||
    !isAllowedProjectWorkspacePath(row.path) ||
    !current.manifest.files.some((f) => f.path === row.path) ||
    (row.side !== undefined &&
      row.side !== "original" &&
      row.side !== "workspace") ||
    ![row.beforeHash, row.afterHash].every(
      (h, i) =>
        typeof h === "string" &&
        (/^[a-f0-9]{64}$/.test(h) ||
          (row.side && h === "missing" && i === (reverse ? 0 : 1))),
    ) ||
    row.beforeHash === row.afterHash ||
    row.digest !== receiptDigest(current, row)
  )
    throw new Error("Invalid project batch receipt.");
}

function validBatch(rows: readonly BatchReceipt[]) {
  return (
    Array.isArray(rows) &&
    rows.length > 0 &&
    rows.length <= (rows[0]?.side ? 16 : 8) &&
    rows.every((row) => !!row?.side === !!rows[0]?.side) &&
    new Set(rows.map((row) => JSON.stringify([row?.side, row?.path]))).size ===
      rows.length
  );
}

async function checkedFile(root: string, path: string, expected: string) {
  const file = await readOriginalProjectFile(root, path);
  if (!file || hash(file.bytes) !== expected)
    throw new ProjectWorkspaceConflictError(
      "File changed outside this batch: " + JSON.stringify(path),
    );
  return file;
}

async function batchBackup(
  current: ProjectWorkspace,
  digest: string,
  expected: string,
  bytes?: Buffer,
) {
  const name = hash(Buffer.from(digest)) + ".bak";
  const path = join(current.backups, name);
  if (bytes && !(await exists(path))) await publishPrivateFile(path, bytes);
  const saved = await readRegularProjectFile(
    current.backups,
    name,
    (await stat(current.backups)).dev,
  );
  if (!saved || hash(saved.bytes) !== expected)
    throw new Error("Project backup failed verification.");
  return saved.bytes;
}

// Work only with updates to existing files. Check again immediately before
// rename so a later external edit is never deliberately overwritten.
async function replaceBatchFile(
  root: string,
  path: string,
  expected: string,
  bytes: Buffer,
) {
  const target = join(root, path);
  const tmp = join(
    dirname(target),
    ".nomo-" + randomBytes(16).toString("hex") + ".tmp",
  );
  await checkedFile(root, path, expected);
  try {
    await writePrivateBytes(tmp, bytes);
    const current = await checkedFile(root, path, expected);
    await chmod(tmp, current.mode);
    await rename(tmp, target);
  } catch (error) {
    await rm(tmp, { force: true }).catch(() => {});
    throw error;
  }
}


export function editedProposal(
  root: string,
  path: string,
  base: Buffer,
  bytes: Buffer,
) {
  if (base.equals(bytes)) return;
  if (bytes.length > 2 * 1024 * 1024 || bytes.includes(0))
    throw new Error("Expected a text draft up to 2 MiB.");
  const beforeHash = hash(base),
    afterHash = hash(bytes);
  const digest = changeDigest(root, path, "update", beforeHash, afterHash);
  const diff = unifiedProjectDiff(path, base, bytes, 32768);
  if (!diff.includes("@@") || shareRedactSecrets(diff) !== diff)
    throw new Error(
      "Cannot safely display this edit. Check for credentials or encoding changes.",
    );
  return { edit: { path, beforeHash, afterHash, bytes, digest }, diff };
}

export async function editorSource(
  workspace: ProjectWorkspace,
  edit: BatchEdit,
) {
  return withProjectWorkspaceLock(workspace, async (current) => {
    checkReceipt(current, edit);
    await checkedFile(current.source, edit.path, edit.beforeHash);
    const original = await checkedFile(
      current.root,
      edit.path,
      edit.beforeHash,
    );
    return { path: edit.path, base: original.bytes, draft: edit.bytes };
  });
}

// Keep verified postimages for historical comparisons even after later edits.
async function savePostimage(
  current: ProjectWorkspace,
  row: BatchReceipt,
  bytes: Buffer,
) {
  await batchBackup(current, "after:" + row.digest, row.afterHash, bytes);
}

export async function editorHistory(
  workspace: ProjectWorkspace,
  receipts: readonly BatchReceipt[],
) {
  return withProjectWorkspaceLock(workspace, async (current) => {
    if (!validBatch(receipts)) throw new Error("Invalid history.");
    const files = [];
    for (const row of receipts) {
      checkReceipt(current, row, true);
      const base =
        row.beforeHash === "missing"
          ? Buffer.alloc(0)
          : await batchBackup(current, row.digest, row.beforeHash);
      const id = "after:" + row.digest;
      const saved = join(current.backups, hash(Buffer.from(id)) + ".bak");
      const draft = (await exists(saved))
        ? await batchBackup(current, id, row.afterHash)
        : (
            await checkedFile(
              receiptRoots(current, row)[0]!,
              row.path,
              row.afterHash,
            )
          ).bytes;
      files.push({
        path: (row.side ? row.side + "/" : "") + row.path,
        base,
        draft,
      });
    }
    return files;
  });
}

export async function reverseProjectBatch(
  workspace: ProjectWorkspace,
  receipts: readonly BatchReceipt[],
) {
  return withProjectWorkspaceLock(workspace, async (current) => {
    const edits: BatchEdit[] = [];
    let diff = "";
    if (!validBatch(receipts)) throw new Error("Invalid batch size.");
    for (const row of receipts) {
      checkReceipt(current, row, true);
      const original = await checkedFile(
        receiptRoots(current, row)[0]!,
        row.path,
        row.afterHash,
      );
      if (!row.side) await checkedFile(current.root, row.path, row.afterHash);
      const missing = row.beforeHash === "missing";
      const bytes = missing
        ? Buffer.alloc(0)
        : await batchBackup(current, row.digest, row.beforeHash);
      const reverse = {
        ...(row.side ? { side: row.side } : {}),
        path: row.path,
        beforeHash: row.afterHash,
        afterHash: row.beforeHash,
      };
      edits.push({
        ...reverse,
        digest: receiptDigest(current, reverse),
        bytes,
      });
      if (row.side)
        diff +=
          "\n" +
          row.side +
          " · " +
          JSON.stringify(row.path) +
          (missing ? " · DELETE (previously absent)" : "") +
          "\n";
      if (row.side) {
        diff +=
          "Current " +
          row.afterHash.slice(0, 12) +
          " → " +
          row.beforeHash.slice(0, 12) +
          "\n";
        diff += recoveryDiff(row.path, original.bytes, bytes) + "\n";
      } else diff += unifiedProjectDiff(row.path, original.bytes, bytes, 32768);
    }
    if (diff.length > 65000)
      throw new Error("Undo diff exceeds the review limit.");
    return { edits, diff };
  });
}

export class BatchRollbackError extends Error {
  readonly conflicts: string[];
  constructor(conflicts: string[], cause: unknown) {
    super(
      conflicts.length
        ? "Rollback incomplete. Inspect " + conflicts.join(", ")
        : "Batch rolled back. All completed writes restored. " +
            (cause instanceof ProjectWorkspaceConflictError
              ? cause.message
              : "Write or verification failed."),
      { cause },
    );
    this.conflicts = conflicts;
  }
}

// A pending receipt is an instruction to restore the pre-write bytes. The
// record never contains project text, absolute paths or unreviewed operations.
const pendingBatch = "pending-batch.json";

async function syncDirectory(directory: string) {
  const handle = await open(directory, "r");
  try {
    await handle.sync();
  } finally {
    await handle.close();
  }
}

async function publishPrivateFile(path: string, bytes: Buffer) {
  const temp = path + "." + randomBytes(16).toString("hex") + ".tmp";
  await writePrivateBytes(temp, bytes);
  try {
    await link(temp, path);
  } finally {
    await rm(temp, { force: true });
  }
}

function journalBytes(
  workspace: ProjectWorkspace,
  transaction: string,
  receipts: readonly BatchReceipt[],
  kept: string[] = [],
  drafts: string[] = [],
  owner?: string,
) {
  const body = JSON.stringify({
    version: 1,
    root: workspace.rootDigest,
    transaction,
    receipts,
    ...(kept.length ? { kept } : {}),
    ...(drafts.length ? { drafts } : {}),
    ...(owner ? { owner } : {}),
  });
  return Buffer.from(
    JSON.stringify({ body, checksum: hash(Buffer.from(body)) }),
  );
}

async function clearJournal(current: ProjectWorkspace) {
  await rm(join(current.control, pendingBatch));
  await syncDirectory(current.control);
}

export type RecoveryDecision = {
  preview: string;
  choice:
    | "keep"
    | "restore"
    | "previous"
    | "next"
    | "commit"
    | "fileBack"
    | "fileNext";
};

export class RecoveryConflict extends BatchRollbackError {
  constructor(conflicts: string[], preview: string, message: string) {
    super(conflicts, new Error("Interrupted batch"));
    this.preview = preview;
    this.review = message;
  }
  readonly preview: string;
  readonly review: string;
}

// Keep exact line terminators, including an unterminated final line.
// Bound both alignment work and the number of interactive decisions.
function recoveryBlocks(current: Buffer | undefined, backup: Buffer) {
  if (
    !current ||
    current.length + backup.length > 524288 ||
    current.includes(0) ||
    backup.includes(0)
  )
    return;
  const left = current.toString(),
    right = backup.toString();
  if (!Buffer.from(left).equals(current) || !Buffer.from(right).equals(backup))
    return;
  const a = left.match(/[^\n]*\n|[^\n]+$/g) ?? [];
  const b = right.match(/[^\n]*\n|[^\n]+$/g) ?? [];
  let i = 0,
    m = a.length,
    n = b.length;
  while (i < m && i < n && a[i] === b[i]) i++;
  while (m > i && n > i && a[m - 1] === b[n - 1]) {
    m--;
    n--;
  }
  const stride = n - i + 1,
    cells = (m - i + 1) * stride;
  if (cells > 2000000 || m === i || n === i) return;
  const lengths = new Uint32Array(cells);
  const start = i;
  const at = (x: number, y: number) => (x - start) * stride + y - start;
  for (let x = m - 1; x >= start; x--)
    for (let y = n - 1; y >= start; y--)
      lengths[at(x, y)] =
        a[x] === b[y]
          ? 1 + lengths[at(x + 1, y + 1)]
          : Math.max(lengths[at(x + 1, y)], lengths[at(x, y + 1)]);
  const blocks: {
    from: number;
    end: number;
    to: number;
    count: number;
    old: string;
    saved: string;
  }[] = [];
  let j = i;
  while (i < m || j < n) {
    if (i < m && j < n && a[i] === b[j]) {
      i++;
      j++;
      continue;
    }
    const from = i,
      to = j;
    while ((i < m || j < n) && !(i < m && j < n && a[i] === b[j])) {
      if (j === n || (i < m && lengths[at(i + 1, j)] >= lengths[at(i, j + 1)]))
        i++;
      else j++;
    }
    const old = a.slice(from, i).join(""),
      saved = b.slice(to, j).join("");
    if (blocks.length >= 64 || Buffer.byteLength(old + saved) > 12000) return;
    blocks.push({ from, end: i, to, count: j - to, old, saved });
  }
  if (blocks.length < 2) return;
  return {
    blocks,
    resultDiff(choices: string) {
      let shift = 0;
      const rows = [];
      for (const [k, part] of blocks.entries()) {
        if (choices[k] !== "r") continue;
        const removed = part.end - part.from;
        rows.push(
          "@@ -" +
            (part.from + Number(removed > 0)) +
            "," +
            removed +
            " +" +
            (part.from + shift + Number(part.count > 0)) +
            "," +
            part.count +
            " @@",
          blockRows(part.old, "-") + blockRows(part.saved, "+"),
        );
        shift += part.count - removed;
      }
      return rows.length
        ? safeRecoveryDiff(rows.join("\n"))
        : "No changes. Keep the current file.";
    },
    merge(choices: string) {
      const lines = a.slice();
      for (let k = blocks.length - 1; k >= 0; k--) {
        const part = blocks[k]!;
        if (choices[k] === "r")
          lines.splice(part.from, part.end - part.from, part.saved);
      }
      return Buffer.from(lines.join(""));
    },
  };
}

function recoveryDiff(
  path: string,
  current: Buffer | undefined,
  backup: Buffer,
) {
  const cleanPath = JSON.stringify(path);
  const bytes = current ?? Buffer.alloc(0);
  let diff: string;
  try {
    diff = unifiedProjectDiff(cleanPath, bytes, backup, 32768);
    if (!current) diff = "Current file is missing.\n" + diff;
    if (
      diffLines(bytes.toString()).join("\n") ===
      diffLines(backup.toString()).join("\n")
    )
      diff += "Line endings or encoding differ.\n";
  } catch {
    diff =
      "Binary or oversized diff. Compare content fingerprints before choosing.";
  }
  return safeRecoveryDiff(diff);
}

function blockRows(text: string, sign: string) {
  if (!text) return "";
  return (
    diffLines(text)
      .map((line) => sign + line + "\n")
      .join("") + (text.endsWith("\n") ? "" : "∖ No newline at end of file\n")
  );
}

function safeRecoveryDiff(diff: string) {
  const safe = shareRedactSecrets(diff).replace(
    /[\x00-\x09\x0b-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g,
    (ch) => "\\u" + ch.charCodeAt(0).toString(16).padStart(4, "0"),
  );
  return safe.length <= 48000
    ? safe
    : "Expanded diff exceeds the display limit.";
}

// A missing file may only be recreated with an exclusive link. Never
// replace a file that arrived after the deletion was previewed.
async function restoreMissing(
  root: string,
  path: string,
  backup: Buffer,
  mode: number,
) {
  const target = join(root, path);
  const tmp = join(
    dirname(target),
    ".nomo-" + randomBytes(16).toString("hex") + ".tmp",
  );
  await writePrivateBytes(tmp, backup);
  try {
    await chmod(tmp, mode);
    if (await readOriginalProjectFile(root, path))
      throw new Error("File reappeared. Review again.");
    await link(tmp, target);
  } finally {
    await rm(tmp, { force: true });
  }
}

async function recoverPendingBatch(
  current: ProjectWorkspace,
  hasReceipt?: (transaction: string) => boolean,
  decision?: RecoveryDecision,
  onRecovery?: RecoveryRecorder,
) {
  const path = join(current.control, pendingBatch);
  if (!(await exists(path))) return;
  const info = await lstat(path);
  if (info.size > 131072) throw new Error("Oversized recovery journal.");
  const text = await readPrivateRegularFile(path);
  const { body } = JSON.parse(text);
  const {
    transaction,
    receipts,
    kept = [],
    drafts = [],
    owner,
  } = JSON.parse(body);
  if (
    typeof transaction !== "string" ||
    !/^[a-f0-9]{32}$/.test(transaction) ||
    !validBatch(receipts) ||
    (owner !== undefined && typeof owner !== "string") ||
    !Array.isArray(kept) ||
    kept.length > 16 ||
    kept.some(
      (value) => typeof value !== "string" || !/^[a-f0-9]{64}$/.test(value),
    ) ||
    !Array.isArray(drafts) ||
    drafts.length > 16 ||
    drafts.some(
      (value) =>
        typeof value !== "string" ||
        !/^[a-f0-9]{64}:[a-f0-9]{64}:[kr]{0,64}(?::[0-9]{1,2})?$/.test(value),
    ) ||
    new Set(drafts.map((value) => value.slice(0, 64))).size !== drafts.length ||
    journalBytes(
      current,
      transaction,
      receipts,
      kept,
      drafts,
      owner,
    ).toString() !== text
  )
    throw new Error("Invalid recovery journal. Inspect project backups.");
  // Timeline may have persisted the successful decision immediately before
  // a crash. That particular transaction has already committed.
  if (hasReceipt?.(transaction)) {
    await clearJournal(current);
    return;
  }
  // Publish before showing the next block. Only revision fingerprints and
  // confirmed choices live in the private journal, never the displayed diff.
  async function checkpoint() {
    const record = journalBytes(
      current,
      transaction,
      receipts,
      kept,
      drafts,
      owner,
    );
    if (record.length > 131072) throw new Error("Oversized recovery journal.");
    const temp = path + "." + randomBytes(16).toString("hex") + ".tmp";
    try {
      await writePrivateBytes(temp, record);
      await rename(temp, path);
      await syncDirectory(current.control);
    } finally {
      await rm(temp, { force: true });
    }
  }
  let refreshed = false;
  const prepared = [];
  for (const row of receipts) {
    checkReceipt(current, row);
    prepared.push({
      row,
      backup: await batchBackup(current, row.digest, row.beforeHash),
    });
  }
  // Read every side before acting. Automatic rollback joins the same write
  // barrier as manual choices whenever the batch contains conflicts.
  type Item = {
    root: string;
    row: BatchReceipt;
    backup: Buffer;
    key: string;
    file: Awaited<ReturnType<typeof readOriginalProjectFile>>;
    actual: string | null;
    base: string;
    automatic: boolean;
    plan: ReturnType<typeof recoveryBlocks>;
    count: number;
    choices: string;
    cursor: number;
    name: string;
  };
  const items: Item[] = [];
  for (const { row, backup } of prepared.reverse()) {
    for (const root of receiptRoots(current, row).reverse()) {
      const side = root === current.root ? "Original" : "Workspace";
      const key = hash(
        Buffer.from(JSON.stringify([transaction, side, row.digest])),
      );
      if (kept.includes(key)) continue;
      const file = await readOriginalProjectFile(root, row.path);
      const actual = file ? hash(file.bytes) : null;
      if (actual === row.beforeHash) continue;
      const base =
        key + ":" + hash(Buffer.from(JSON.stringify([actual, file?.mode])));
      const saved = drafts.find((v: string) => v.startsWith(key + ":")) as
        string | undefined;
      const automatic = (actual ?? "missing") === row.afterHash && !saved;
      const plan = automatic ? undefined : recoveryBlocks(file?.bytes, backup);
      const count = plan?.blocks.length ?? 1;
      const [confirmed = "", position] =
        saved?.slice(base.length + 1).split(":") ?? [];
      let choices = automatic ? "r" : confirmed;
      let cursor = position === undefined ? choices.length : Number(position);
      if (
        saved &&
        (!saved.startsWith(base + ":") ||
          choices.length > count ||
          cursor > choices.length)
      ) {
        choices = "";
        cursor = 0;
        refreshed = true;
      }
      const name =
        side +
        "  " +
        JSON.stringify(row.path).replace(
          /[\u202a-\u202e\u2066-\u2069]/g,
          (ch) => "\\u" + ch.charCodeAt(0).toString(16),
        );
      items.push({
        root,
        row,
        backup,
        key,
        file,
        actual,
        base,
        automatic,
        plan,
        count,
        choices,
        cursor,
        name,
      });
    }
  }
  const pending = items.filter((item) => !item.automatic);

  const output = (item: Item) =>
    !item.choices.includes("r")
      ? item.file?.bytes
      : item.plan
        ? item.plan.merge(item.choices)
        : item.backup;
  if (pending.length) {
    const last = drafts.at(-1);
    let focus = Math.max(
      0,
      pending.findIndex((item) => last?.startsWith(item.key + ":")),
    );
    const complete = (item: Item) => item.choices.length === item.count;
    if (
      pending[focus]!.cursor === pending[focus]!.count &&
      !pending.every(complete)
    )
      focus = pending.findIndex((item) => !complete(item));
    const finished = () =>
      pending.every(complete) &&
      pending[focus]!.cursor === pending[focus]!.count;
    const snapshot = (item: Item) =>
      item.base + ":" + item.choices + ":" + item.cursor;
    const token = () =>
      JSON.stringify([
        focus,
        ...items.map((item) => (item.automatic ? item.base : snapshot(item))),
      ]);
    const valid = decision && decision.preview === token() && !refreshed;
    const action = valid ? decision.choice : undefined;
    const selected = pending[focus]!;
    if (action === "commit" && !finished())
      throw new Error("A complete result preview is required.");
    if (action && action !== "commit") {
      if (action === "fileBack" || action === "fileNext") {
        focus =
          (focus + (action === "fileBack" ? -1 : 1) + pending.length) %
          pending.length;
        const target = pending[focus]!;
        target.cursor = Math.min(target.cursor, target.count - 1);
      } else if (action === "previous") {
        selected.cursor = Math.max(0, selected.cursor - 1);
      } else {
        if (action === "next")
          selected.cursor = Math.min(
            selected.cursor + 1,
            selected.choices.length,
          );
        else if (
          (action === "keep" || action === "restore") &&
          selected.cursor < selected.count
        ) {
          const i = selected.cursor++;
          selected.choices =
            selected.choices.slice(0, i) +
            (action === "keep" ? "k" : "r") +
            selected.choices.slice(i + 1);
        } else throw new Error("Unknown recovery choice.");
        if (selected.cursor === selected.count && !pending.every(complete)) {
          focus = pending.findIndex((item) => !complete(item));
        }
      }
    }
    const first = pending[focus]!;
    // Last entry stores focus. Preserve the cursor for every other file.
    const nextDrafts = [...pending.filter((item) => item !== first), first].map(
      snapshot,
    );
    if (JSON.stringify(nextDrafts) !== JSON.stringify(drafts)) {
      drafts.splice(0, drafts.length, ...nextDrafts);
      await checkpoint();
    }
    const result = finished();
    const files = pending.map((item) => item.name);
    const review = result
      ? [
          "RESULT   /   FINAL DIFF",
          items.length +
            " file sides · " +
            pending.length +
            " conflicts · one approval",
          ...items.flatMap((item) => {
            const bytes = output(item);
            return [
              "",
              "▸  " + item.name,
              item.automatic
                ? "Automatic rollback"
                : item.choices
                    .split("")
                    .map((c, i) => i + 1 + (c === "k" ? " Keep" : " Restore"))
                    .join("  "),
              "− Current " +
                (item.actual?.slice(0, 12) ?? "deleted") +
                "   + Result " +
                (bytes ? hash(bytes).slice(0, 12) : "deleted"),
              !item.choices.includes("r")
                ? "No changes. Keep the current file."
                : item.plan
                  ? item.plan.resultDiff(item.choices)
                  : recoveryDiff(item.row.path, item.file?.bytes, item.backup),
            ];
          }),
        ]
      : [
          "BLOCK RECOVERY   /   " +
            pending.filter((item) => !complete(item)).length +
            " remaining",
          "▸  " + first.name,
          "File " +
            (focus + 1) +
            " / " +
            pending.length +
            "   ·   b/f Files   ·   [ ] Blocks",
          ...pending
            .filter((item) => item !== first)
            .map(
              (item) =>
                (complete(item) ? "✓ " : "○ ") +
                item.name +
                "   " +
                item.choices.length +
                "/" +
                item.count,
            ),
          "− Current  " +
            (first.actual?.slice(0, 12) ?? "deleted") +
            "    + Backup  " +
            first.row.beforeHash.slice(0, 12),
          "BLOCK " +
            (first.cursor + 1) +
            " / " +
            first.count +
            "   ·   " +
            (first.choices[first.cursor]
              ? "Saved: " +
                (first.choices[first.cursor] === "k" ? "Keep" : "Restore")
              : "Awaiting choice"),
          "Keep " +
            (first.choices.split("k").length - 1) +
            "   Restore " +
            (first.choices.split("r").length - 1) +
            "   ·   Saved automatically · Esc later",
        ];
    if (!result) {
      const part = first.plan?.blocks[first.cursor];
      if (part)
        review.push(
          "@@ -" +
            (part.from + 1) +
            "," +
            (part.end - part.from) +
            " +" +
            (part.to + 1) +
            "," +
            part.count +
            " @@",
          safeRecoveryDiff(
            blockRows(part.old, "-") + blockRows(part.saved, "+"),
          ),
        );
      else
        review.push(
          recoveryDiff(first.row.path, first.file?.bytes, first.backup),
        );
    }
    if (refreshed || (decision && !valid))
      review.splice(
        2,
        0,
        "File changed during review. Check the refreshed diff.",
      );
    const message = review.join("\n");
    if (
      message.length > 65536 ||
      (result && review.includes("Expanded diff exceeds the display limit."))
    )
      throw new Error("Conflict review exceeds its display limit.");
    if (action !== "commit")
      throw new RecoveryConflict(files, token(), message);
  }
  const recovered: BatchReceipt[] = [];
  if (pending.length && onRecovery) {
    for (const item of items) {
      if (!item.choices.includes("r")) continue;
      const row: BatchReceipt = {
        side: item.root === current.root ? "original" : "workspace",
        path: item.row.path,
        beforeHash: item.actual ?? "missing",
        afterHash: hash(output(item)!),
        digest: "",
      };
      if (row.beforeHash === row.afterHash) continue;
      row.digest = receiptDigest(current, row);
      if (item.file)
        await batchBackup(current, row.digest, row.beforeHash, item.file.bytes);
      await savePostimage(current,row,output(item)!);
      recovered.push(row);
    }
    await syncDirectory(current.backups);
  }
  const applied: Item[] = [];
  try {
    for (const item of items) {
      const { root, row, file, actual } = item;
      if (!item.choices.includes("r")) continue;
      const bytes = output(item)!;
      if (file) await replaceBatchFile(root, row.path, actual!, bytes);
      else
        await restoreMissing(
          root,
          row.path,
          bytes,
          current.manifest.files.find((f) => f.path === row.path)!.mode,
        );
      applied.push(item);
      await syncDirectory(dirname(join(root, row.path)));
    }
    if (recovered.length && onRecovery)
      onRecovery(current.rootDigest, transaction, recovered, owner);
    else if (pending.length) {
      kept.push(...pending.map((item) => item.key));
      drafts.length = 0;
      await checkpoint();
    }
  } catch (error) {
    const failed = [];
    for (const item of applied.reverse()) {
      const { root, row, file } = item;
      try {
        const expected = hash(output(item)!);
        if (file) await replaceBatchFile(root, row.path, expected, file.bytes);
        else {
          await checkedFile(root, row.path, expected);
          await rm(join(root, row.path));
        }
        await syncDirectory(dirname(join(root, row.path)));
      } catch {
        failed.push(item.name);
      }
    }
    if (failed.length) throw new BatchRollbackError(failed, error);
    throw error;
  }
  await clearJournal(current);
}
export async function writeProjectBatch(
  workspace: ProjectWorkspace,
  edits: readonly BatchEdit[],
  evidence: (
    path: string,
    digest: string,
    operation?: "add" | "update" | "delete",
  ) => Promise<void>,
  finalize?: (receipts: BatchReceipt[], transaction: string) => void,
  owner?: string,
) {
  return withProjectWorkspaceLock(workspace, async (current) => {
    if (!validBatch(edits))
      throw new Error("Invalid batch size or duplicate path.");
    const prepared = [];
    let total = current.manifest.totalBytes;
    for (const row of edits) {
      checkReceipt(current, row);
      if (
        row.afterHash === "missing"
          ? row.bytes.length !== 0
          : hash(row.bytes) !== row.afterHash
      )
        throw new Error("Batch bytes changed.");
      const original = await checkedFile(
        row.side === "workspace" ? current.source : current.root,
        row.path,
        row.beforeHash,
      );
      if (!row.side)
        await checkedFile(current.source, row.path, row.beforeHash);
      if (row.side !== "original")
        total +=
          row.bytes.length -
          current.manifest.files.find((f) => f.path === row.path)!.size;
      assertProjectWorkspaceLimits(
        current.manifest.fileCount,
        row.bytes.length,
        total,
      );
      const backup = await batchBackup(
        current,
        row.digest,
        row.beforeHash,
        original.bytes,
      );
      if(!row.side)await savePostimage(current,row,row.bytes);
      prepared.push({ row, backup });
    }
    const receipts = edits.map(
      ({ path, digest, beforeHash, afterHash, side }) => ({
        ...(side ? { side } : {}),
        path,
        digest,
        beforeHash,
        afterHash,
      }),
    );
    const transaction = randomBytes(16).toString("hex");
    const record = journalBytes(current, transaction, receipts, [], [], owner);
    if (record.length > 131072)
      throw new Error("Recovery journal exceeds its limit.");
    await syncDirectory(current.backups);
    await publishPrivateFile(join(current.control, pendingBatch), record);
    await syncDirectory(current.control);
    const journal: {
      root: string;
      row: BatchEdit;
      backup: Buffer;
      mode: number;
    }[] = [];
    try {
      for (const { row, backup } of prepared) {
        for (const root of receiptRoots(current, row)) {
          let mode = 0;
          if (row.afterHash === "missing") {
            mode = (await checkedFile(root, row.path, row.beforeHash)).mode;
            await rm(join(root, row.path));
          } else
            await replaceBatchFile(root, row.path, row.beforeHash, row.bytes);
          journal.push({ root, row, backup, mode });
          await syncDirectory(dirname(join(root, row.path)));
        }
        if (row.side !== "workspace")
          await evidence(
            row.path,
            row.digest,
            row.afterHash === "missing" ? "delete" : "update",
          );
      }
      finalize?.(receipts, transaction);
    } catch (error) {
      const conflicts = new Set<string>();
      for (const { root, row, backup, mode } of journal.reverse()) {
        try {
          if (row.afterHash === "missing")
            await restoreMissing(root, row.path, backup, mode);
          else await replaceBatchFile(root, row.path, row.afterHash, backup);
          await syncDirectory(dirname(join(root, row.path)));
        } catch {
          conflicts.add(JSON.stringify(row.path));
          continue;
        }
        if (root === current.root) {
          const reverse = receiptDigest(current, {
            path: row.path,
            side: row.side,
            beforeHash: row.afterHash,
            afterHash: row.beforeHash,
          });
          try {
            await evidence(
              row.path,
              reverse,
              row.afterHash === "missing" ? "add" : "update",
            );
          } catch {
            conflicts.add("ledger for " + JSON.stringify(row.path));
          }
        }
      }
      if (!conflicts.size) await clearJournal(current);
      throw new BatchRollbackError([...conflicts], error);
    }
    await clearJournal(current);
    return receipts;
  });
}

export async function applyProjectWorkspaceChange(
  workspace: ProjectWorkspace,
  path: string,
  digest: string,
  revision?: string,
): Promise<{ readonly path: string; readonly operation: ProjectWorkspaceChange["operation"]; readonly alreadyApplied: boolean }> {
  return withProjectWorkspaceLock(workspace, async (current) => {
    if (!isValidRelativePath(path) || isProtectedProjectPath(path))
      throw new Error("Project apply path is not permitted.");
    if (!/^[a-f0-9]{64}$/.test(digest))
      throw new ProjectWorkspaceConflictError("Project change digest is invalid or stale.");
    const status = await collectProjectWorkspaceStatus(current);
    let change = status.changes.find((item) => item.path === path);
    if (revision && current.manifest.files.some((entry) => entry.path === path)) {
      // The immutable manifest tracks cumulative changes. Bind a follow-up
      // to the actual approved pair, including a return to the baseline.
      const copy = await readRegularProjectFile(current.source, path, (await stat(current.source)).dev);
      if (!copy) throw new ProjectWorkspaceConflictError("Reviewed file disappeared.");
      const afterHash = hash(copy.bytes);
      change = {
        path, operation: "update", beforeHash: revision, afterHash,
        digest: changeDigest(current.rootDigest, path, "update", revision, afterHash),
      };
    }
    if (!change || change.digest !== digest)
      throw new ProjectWorkspaceConflictError("Project change digest is stale.");
    const original = await readOriginalProjectFile(current.root, path);
    const originalHash = original ? hash(original.bytes) : null;
    if (originalHash === change.afterHash)
      return { path, operation: change.operation, alreadyApplied: true };
    if (originalHash !== change.beforeHash)
      throw new ProjectWorkspaceConflictError("Original project file changed after review.");

    if (original) {
      const backupPath = join(current.backups, `${hash(Buffer.from(change.digest))}.bak`);
      if (await exists(backupPath)) {
        const backup = await readRegularProjectFile(
          current.backups,
          basename(backupPath),
          (await stat(current.backups)).dev,
        );
        if (!backup || hash(backup.bytes) !== change.beforeHash)
          throw new Error("Project apply backup failed verification.");
      } else {
        await writePrivateBytes(backupPath, original.bytes);
        const backup = await readRegularProjectFile(
          current.backups,
          basename(backupPath),
          (await stat(current.backups)).dev,
        );
        if (!backup || hash(backup.bytes) !== change.beforeHash)
          throw new Error("Project apply backup failed verification.");
      }
    }

    const target = join(current.root, ...path.split("/"));
    if (change.operation === "delete") {
      await rm(target);
      return { path, operation: change.operation, alreadyApplied: false };
    }
    const sourceRoot = await stat(current.source);
    const edited = await readRegularProjectFile(current.source, path, sourceRoot.dev);
    if (!edited || hash(edited.bytes) !== change.afterHash)
      throw new ProjectWorkspaceConflictError("Project workspace file changed after review.");
    await ensureProjectParentDirectories(current.root, path);
    const parent = dirname(target);
    const temporary = join(parent, `.nomo-${randomBytes(16).toString("hex")}.tmp`);
    try {
      const handle = await open(temporary, "wx", 0o600);
      try {
        await handle.writeFile(edited.bytes);
        await handle.chmod(original?.mode ?? edited.mode);
        await handle.sync();
      } finally {
        await handle.close();
      }
      if (change.operation === "add") {
        await link(temporary, target);
      } else {
        await rename(temporary, target);
      }
    } finally {
      await rm(temporary, { force: true });
    }
    return { path, operation: change.operation, alreadyApplied: false };
  });
}

async function readOriginalProjectFile(
  root: string,
  path: string,
): Promise<{ readonly bytes: Buffer; readonly mode: number } | undefined> {
  const rootInfo = await stat(root);
  let parent = root;
  for (const segment of path.split("/").slice(0, -1)) {
    parent = join(parent, segment);
    let info: Stats;
    try {
      info = await lstat(parent);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return undefined;
      throw error;
    }
    if (info.isSymbolicLink() || !info.isDirectory() || info.dev !== rootInfo.dev)
      throw new ProjectWorkspaceConflictError("Original project path is not a regular directory.");
    if (!isWithin(root, await realpath(parent)))
      throw new ProjectWorkspaceConflictError("Original project path escapes its root.");
  }
  const target = join(root, ...path.split("/"));
  let info: Stats;
  try {
    info = await lstat(target);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return undefined;
    throw error;
  }
  if (
    info.isSymbolicLink() ||
    !info.isFile() ||
    info.dev !== rootInfo.dev ||
    info.nlink > 1
  ) throw new ProjectWorkspaceConflictError("Original project file is not a safe regular file.");
  const file = await readRegularProjectFile(root, path, rootInfo.dev);
  if (!file) throw new ProjectWorkspaceConflictError("Original project file changed during review.");
  return file;
}

async function ensureProjectParentDirectories(root: string, path: string): Promise<void> {
  let parent = root;
  for (const segment of path.split("/").slice(0, -1)) {
    parent = join(parent, segment);
    try {
      await mkdir(parent, { mode: 0o700 });
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
    }
    const info = await lstat(parent);
    if (info.isSymbolicLink() || !info.isDirectory() || !isWithin(root, await realpath(parent)))
      throw new ProjectWorkspaceConflictError("Original project path is not a safe directory.");
  }
}

function changeDigest(
  rootDigest: string,
  path: string,
  operation: ProjectWorkspaceChange["operation"],
  beforeHash: string | null,
  afterHash: string | null,
) {
  return hash(
    Buffer.from(
      JSON.stringify({ rootDigest, path, operation, beforeHash, afterHash }),
    ),
  );
}

async function collectProjectWorkspaceStatus(
  workspace: ProjectWorkspace,
): Promise<ProjectWorkspaceStatus> {
  const baseline = new Map(workspace.manifest.files.map((file) => [file.path, file]));
  const sourceRoot = await lstat(workspace.source);
  if (!sourceRoot.isDirectory() || sourceRoot.isSymbolicLink())
    throw new Error("Project workspace source is invalid.");
  const current = new Map<string, { readonly sha256: string; readonly size: number }>();
  const blocked = new Set<string>();
  let totalBytes = 0;
  const visit = async (prefix: string): Promise<void> => {
    const parent = prefix ? join(workspace.source, ...prefix.split("/")) : workspace.source;
    const entries = await readdir(parent, { withFileTypes: true });
    for (const entry of entries) {
      const path = prefix ? `${prefix}/${entry.name}` : entry.name;
      if (!isValidRelativePath(path) || isProtectedProjectPath(path)) continue;
      const fullPath = join(parent, entry.name);
      const info = await lstat(fullPath);
      if (info.isSymbolicLink()) {
        blocked.add(path);
        continue;
      }
      if (info.isDirectory()) {
        await visit(path);
        continue;
      }
      if (!info.isFile()) {
        blocked.add(path);
        continue;
      }
      if (current.size >= PROJECT_WORKSPACE_LIMITS.files)
        throw new ProjectWorkspaceLimitError("Project workspace contains too many files.");
      const file = await readRegularProjectFile(workspace.source, path, sourceRoot.dev);
      if (!file) {
        blocked.add(path);
        continue;
      }
      const nextTotalBytes = totalBytes + file.bytes.length;
      assertProjectWorkspaceLimits(current.size + 1, file.bytes.length, nextTotalBytes);
      totalBytes = nextTotalBytes;
      current.set(path, { sha256: hash(file.bytes), size: file.bytes.length });
    }
  };
  await visit("");
  const changes: ProjectWorkspaceChange[] = [];
  const addChange = (
    path: string,
    operation: ProjectWorkspaceChange["operation"],
    beforeHash: string | null,
    afterHash: string | null,
  ) => {
    const digest = changeDigest(workspace.rootDigest, path, operation, beforeHash, afterHash);
    changes.push({ path, operation, beforeHash, afterHash, digest });
  };
  for (const [path, original] of baseline) {
    if (isBlockedWorkspacePath(path, blocked)) continue;
    const edited = current.get(path);
    if (!edited) addChange(path, "delete", original.sha256, null);
    else if (edited.sha256 !== original.sha256)
      addChange(path, "update", original.sha256, edited.sha256);
  }
  for (const [path, edited] of current) {
    if (!baseline.has(path)) addChange(path, "add", null, edited.sha256);
  }
  changes.sort((left, right) => left.path.localeCompare(right.path));
  return {
    added: changes.filter((change) => change.operation === "add").length,
    modified: changes.filter((change) => change.operation === "update").length,
    deleted: changes.filter((change) => change.operation === "delete").length,
    changes,
  };
}

function isBlockedWorkspacePath(path: string, blocked: ReadonlySet<string>): boolean {
  let candidate = path;
  while (candidate) {
    if (blocked.has(candidate)) return true;
    const separator = candidate.lastIndexOf("/");
    candidate = separator < 0 ? "" : candidate.slice(0, separator);
  }
  return false;
}

function unifiedProjectDiff(
  path: string,
  beforeBytes: Buffer,
  afterBytes: Buffer,
  maxBytes: number,
): string {
  if (!Number.isSafeInteger(maxBytes) || maxBytes < 1)
    throw new Error("Project diff limit must be a positive safe integer.");
  if (beforeBytes.includes(0) || afterBytes.includes(0))
    throw new Error("Binary project files do not support text diffs.");
  let before: string;
  let after: string;
  try {
    const decoder = new TextDecoder("utf-8", { fatal: true });
    before = decoder.decode(beforeBytes);
    after = decoder.decode(afterBytes);
  } catch {
    throw new Error("Binary project files do not support text diffs.");
  }
  // Reopening /changes should not expose unchanged gaps between line edits.
  if (
    before.length <= 524288 &&
    after.length <= 524288 &&
    before.endsWith("\n") === after.endsWith("\n")
  ) {
    const left = diffLines(before),
      right = diffLines(after);
    if (left.length === right.length) {
      const rows = ["--- a/" + path, "+++ b/" + path];
      for (let i = 0; i < left.length; i++) {
        if (left[i] === right[i]) continue;
        const start = i;
        while (i + 1 < left.length && left[i + 1] !== right[i + 1]) i++;
        const count = i - start + 1;
        const range = start + 1 + "," + count;
        rows.push("@@ -" + range + " +" + range + " @@");
        for (let j = start; j <= i; j++) rows.push("-" + left[j]);
        for (let j = start; j <= i; j++) rows.push("+" + right[j]);
      }
      if (rows.length > 2) {
        const diff = rows.join("\n") + "\n";
        if (Buffer.byteLength(diff) > maxBytes)
          throw new ProjectWorkspaceLimitError(
            "Project diff exceeds the output limit.",
          );
        return diff;
      }
    }
  }
  let prefix = 0;
  while (prefix < before.length && prefix < after.length && before[prefix] === after[prefix])
    prefix++;
  while (prefix > 0 && before[prefix - 1] !== "\n") prefix--;
  let beforeSuffix = before.length;
  let afterSuffix = after.length;
  while (
    beforeSuffix > prefix &&
    afterSuffix > prefix &&
    before[beforeSuffix - 1] === after[afterSuffix - 1]
  ) {
    beforeSuffix--;
    afterSuffix--;
  }
  while (beforeSuffix < before.length && before[beforeSuffix] !== "\n") beforeSuffix++;
  while (afterSuffix < after.length && after[afterSuffix] !== "\n") afterSuffix++;
  if (beforeSuffix < before.length) beforeSuffix++;
  if (afterSuffix < after.length) afterSuffix++;
  const oldPart = before.slice(prefix, beforeSuffix);
  const newPart = after.slice(prefix, afterSuffix);
  if (Buffer.byteLength(oldPart) + Buffer.byteLength(newPart) > maxBytes)
    throw new ProjectWorkspaceLimitError("Project diff exceeds the output limit.");
  const oldLines = diffLines(oldPart);
  const newLines = diffLines(newPart);
  const oldLine = countLines(before.slice(0, prefix)) + 1;
  const newLine = countLines(after.slice(0, prefix)) + 1;
  const hunk = `@@ -${oldLine},${oldLines.length} +${newLine},${newLines.length} @@\n`;
  const text = [
    `--- a/${path}`,
    `+++ b/${path}`,
    hunk.trimEnd(),
    ...oldLines.map((line) => `-${line}`),
    ...newLines.map((line) => `+${line}`),
  ].join("\n") + "\n";
  if (Buffer.byteLength(text, "utf8") > maxBytes)
    throw new ProjectWorkspaceLimitError("Project diff exceeds the output limit.");
  return text;
}

function diffLines(text: string): string[] {
  if (text === "") return [];
  const lines = text.split("\n");
  if (lines.at(-1) === "") lines.pop();
  return lines;
}

function countLines(text: string): number {
  let count = 0;
  for (const character of text) if (character === "\n") count++;
  return count;
}
async function acquireProjectWorkspaceLock(path: string): Promise<ProjectWorkspaceLock> {
  for (let attempt = 0; attempt < 2; attempt++) {
    const content = JSON.stringify({
      host: hostname(),
      pid: process.pid,
      nonce: randomBytes(16).toString("hex"),
    });
    let handle: FileHandle;
    try {
      const candidate = path + "." + randomBytes(16).toString("hex");
      await writePrivateFile(candidate, content);
      try {
        await link(candidate, path);
        handle = await open(path, "r");
      } finally {
        await rm(candidate, { force: true });
      }
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EEXIST")
        throw error;
      if (attempt === 0 && await reclaimStaleProjectWorkspaceLock(path)) continue;
      throw new Error("Project workspace is being prepared by another process.");
    }
    try {
      return { path, content, handle, identity: await handle.stat() };
    } catch (error) {
      await handle.close();
      throw error;
    }
  }
  throw new Error("Project workspace could not be locked.");
}

async function reclaimStaleProjectWorkspaceLock(path: string): Promise<boolean> {
  let content: string;
  try {
    content = await readPrivateRegularFile(path);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return true;
    return false;
  }
  let owner: unknown;
  try {
    owner = JSON.parse(content);
  } catch {
    return false;
  }
  if (
    !owner ||
    typeof owner !== "object" ||
    !("host" in owner) ||
    owner.host !== hostname() ||
    !("pid" in owner) ||
    typeof owner.pid !== "number" ||
    !Number.isSafeInteger(owner.pid) ||
    owner.pid < 1 ||
    !("nonce" in owner) ||
    typeof owner.nonce !== "string" ||
    !/^[a-f0-9]{32}$/.test(owner.nonce)
  ) return false;
  if (processIsAlive(owner.pid)) return false;
  const identity = await lstat(path);
  if (identity.isSymbolicLink() || !identity.isFile()) return false;
  return removeProjectWorkspaceLock(path, identity, content);
}

function processIsAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code === "ESRCH") return false;
    if (code === "EPERM") return true;
    throw error;
  }
}

async function releaseProjectWorkspaceLock(lock: ProjectWorkspaceLock): Promise<void> {
  await lock.handle.close();
  await removeProjectWorkspaceLock(lock.path, lock.identity, lock.content);
}

async function removeProjectWorkspaceLock(
  path: string,
  identity: Stats,
  expectedContent?: string,
): Promise<boolean> {
  try {
    const current = await lstat(path);
    if (
      current.isSymbolicLink() ||
      !current.isFile() ||
      current.dev !== identity.dev ||
      current.ino !== identity.ino
    ) return false;
    if (expectedContent !== undefined && await readFile(path, "utf8") !== expectedContent)
      return false;
    await rm(path, { force: true });
    return true;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return false;
    throw error;
  }
}

async function ensureDataRoot(raw: string): Promise<string> {
  if (typeof raw !== "string" || !raw || /[\u0000-\u001f\u007f]/.test(raw))
    throw new Error("A valid Workbench data root is required.");
  const requested = resolve(raw);
  await mkdir(requested, { recursive: true, mode: 0o700 });
  const root = await realpath(requested);
  if (!(await stat(root)).isDirectory())
    throw new Error("Workbench data root must be a directory.");
  if (process.platform === "win32") {
    const userDataRoot = await realpath(dataDir(homedir()));
    if (!isWithin(userDataRoot, root))
      throw new Error("Windows project workspaces must be stored under the user's NOMO data directory.");
  }
  return root;
}

async function listGitPaths(root: string): Promise<string[]> {
  const env = isolatedGitEnvironment();
  try {
    const gitRoot = execFileSync(
      "git",
      ["-c", "core.fsmonitor=false", "rev-parse", "--show-toplevel"],
      { cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], maxBuffer: 8_192 },
    ).trimEnd();
    if (await realpath(gitRoot) !== root)
      throw new Error("not a Git root");
  } catch {
    throw new Error("Selected project must be the root of its Git working tree.");
  }

  const child = spawn(
    "git",
    ["-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
    { cwd: root, env, stdio: ["ignore", "pipe", "pipe"], windowsHide: true },
  );
  const paths: string[] = [];
  let pending = Buffer.alloc(0);
  let parseError: Error | undefined;
  child.stdout.on("data", (chunk: Buffer) => {
    if (parseError) return;
    const combined = pending.length ? Buffer.concat([pending, chunk]) : chunk;
    let start = 0;
    for (let index = 0; index < combined.length; index++) {
      if (combined[index] !== 0) continue;
      if (paths.length >= PROJECT_WORKSPACE_LIMITS.files) {
        parseError = new ProjectWorkspaceLimitError("Project contains too many Git entries.");
        child.kill("SIGTERM");
        return;
      }
      let path: string;
      try {
        path = gitPathDecoder.decode(combined.subarray(start, index));
      } catch {
        parseError = new Error("Git paths must be valid UTF-8.");
        child.kill("SIGTERM");
        return;
      }
      if (!isValidRelativePath(path)) {
        parseError = new Error("Git returned an unsupported project path.");
        child.kill("SIGTERM");
        return;
      }
      paths.push(path);
      start = index + 1;
    }
    pending = Buffer.from(combined.subarray(start));
    if (pending.length > 4_096) {
      parseError = new Error("Git returned a project path that is too long.");
      child.kill("SIGTERM");
    }
  });
  child.stderr.resume();
  const exitCode = await new Promise<number>((resolveExit, reject) => {
    child.once("error", reject);
    child.once("close", (code) => resolveExit(code ?? -1));
  });
  if (parseError) throw parseError;
  if (exitCode !== 0 || pending.length !== 0)
    throw new Error("Could not safely enumerate the selected Git project.");
  paths.sort();
  return paths;
}

function isolatedGitEnvironment(): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { ...process.env };
  for (const key of [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CEILING_DIRECTORIES",
    "GIT_EXEC_PATH",
    "GIT_CONFIG_PARAMETERS",
  ]) delete env[key];
  for (const key of Object.keys(env))
    if (key.startsWith("GIT_TRACE")) delete env[key];
  env.GIT_CONFIG_NOSYSTEM = "1";
  env.GIT_TERMINAL_PROMPT = "0";
  env.GIT_OPTIONAL_LOCKS = "0";
  env.GIT_CONFIG_COUNT = "3";
  env.GIT_CONFIG_KEY_0 = "core.fsmonitor";
  env.GIT_CONFIG_VALUE_0 = "false";
  env.GIT_CONFIG_KEY_1 = "core.untrackedCache";
  env.GIT_CONFIG_VALUE_1 = "false";
  env.GIT_CONFIG_KEY_2 = "credential.helper";
  env.GIT_CONFIG_VALUE_2 = "";
  return env;
}

function isValidRelativePath(path: string): boolean {
  if (!path || /[\u0000-\u001f\u007f\\]/.test(path) || isAbsolute(path)) return false;
  if (/^[a-z]:/i.test(path)) return false;
  const parts = path.split("/");
  if (parts.some((part) => part === "" || part === "." || part === "..")) return false;
  if (process.platform === "win32") {
    const reservedDevice = /^(?:con|prn|aux|nul|conin\$|conout\$|com[1-9¹²³]|lpt[1-9¹²³])(?:\..*)?$/i;
    if (parts.some((part) =>
      /[<>:"|?*]/.test(part) ||
      /[. ]$/.test(part) ||
      reservedDevice.test(part)
    )) return false;
  }
  return true;
}

function isProtectedProjectPath(path: string): boolean {
  if (!isValidRelativePath(path)) return true;
  const normalized = path.toLowerCase();
  const parts = normalized.split("/");
  const base = parts.at(-1)!;
  if (parts.some((part) => VCS_DIRECTORIES[part] || BUILD_DIRECTORIES[part]))
    return true;
  if (parts.some((part) => part === ".ssh" || part === "secrets" || part === "credentials"))
    return true;
  if (parts.some((part) => part.startsWith(".env"))) return true;
  if (parts.some((part) => part.startsWith("id_rsa") || part.startsWith("id_ed25519")))
    return true;
  if (SECRET_EXTENSIONS[base.slice(base.lastIndexOf("."))]) return true;
  return normalized === "packages/cli/src/tui" || normalized.startsWith("packages/cli/src/tui/");
}

async function readRegularProjectFile(
  root: string,
  path: string,
  rootDevice: number,
): Promise<{ readonly bytes: Buffer; readonly mode: number } | undefined> {
  const segments = path.split("/");
  let parent = root;
  for (const segment of segments.slice(0, -1)) {
    parent = join(parent, segment);
    const info = await lstat(parent);
    if (info.isSymbolicLink() || !info.isDirectory())
      throw new Error("Project path changed during workspace preparation.");
    if (!isWithin(root, await realpath(parent)))
      throw new Error("Project path escapes its canonical root.");
  }
  const source = join(root, ...segments);
  const before = await lstat(source);
  if (before.isSymbolicLink()) return undefined;
  if (!before.isFile()) return undefined;
  if (before.dev !== rootDevice || before.nlink > 1)
    throw new Error("Project files on another volume or with hard links are not supported.");
  if (before.size > PROJECT_WORKSPACE_LIMITS.fileBytes)
    throw new ProjectWorkspaceLimitError(`Project file exceeds the per-file limit: ${path}`);
  const handle = await open(source, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0));
  try {
    const opened = await handle.stat();
    if (!opened.isFile() || opened.dev !== before.dev || opened.ino !== before.ino)
      throw new Error("Project file changed during workspace preparation.");
    const bytes = await handle.readFile();
    const after = await handle.stat();
    if (bytes.length !== before.size || after.size !== before.size || after.mtimeMs !== opened.mtimeMs)
      throw new Error("Project file changed during workspace preparation.");
    return { bytes, mode: before.mode & 0o777 };
  } finally {
    await handle.close();
  }
}

async function writePrivateFile(path: string, content: string): Promise<void> {
  await writePrivateBytes(path, Buffer.from(content, "utf8"));
}

async function writePrivateBytes(path: string, content: Buffer): Promise<void> {
  const handle = await open(path, "wx", 0o600);
  try {
    await handle.writeFile(content);
    await handle.sync();
  } finally {
    await handle.close();
  }
}

async function loadProjectWorkspace(
  root: string,
  directory: string,
  rootDigest: string,
): Promise<ProjectWorkspace> {
  const directoryInfo = await lstat(directory);
  if (!directoryInfo.isDirectory() || directoryInfo.isSymbolicLink())
    throw new Error("Project workspace directory is not owned by Workbench.");
  const control = join(directory, "control");
  const source = join(directory, "source");
  const backups = join(control, "backups");
  const baseline = join(control, "baseline");
  for (const path of [control, source, backups, baseline]) {
    const info = await lstat(path);
    if (!info.isDirectory() || info.isSymbolicLink())
      throw new Error("Project workspace metadata is invalid.");
  }
  const ownerPath = join(control, "owner.json");
  const manifestPath = join(control, "manifest.json");
  const owner = JSON.parse(await readPrivateRegularFile(ownerPath)) as {
    readonly version?: unknown;
    readonly rootDigest?: unknown;
  };
  if (owner.version !== CONTROL_METADATA_VERSION || owner.rootDigest !== rootDigest)
    throw new Error("Project workspace ownership could not be verified.");
  const manifest = JSON.parse(await readPrivateRegularFile(manifestPath)) as ProjectWorkspaceManifest;
  validateManifest(manifest, rootDigest);
  return {
    root,
    rootDigest,
    displayName: manifest.displayName,
    directory,
    source,
    control,
    ownerPath,
    manifestPath,
    backups,
    baseline,
    manifest,
  };
}

async function readPrivateRegularFile(path: string): Promise<string> {
  const info = await lstat(path);
  if (!info.isFile() || info.isSymbolicLink())
    throw new Error("Project workspace metadata is not a regular file.");
  return readFile(path, "utf8");
}

function validateManifest(manifest: ProjectWorkspaceManifest, rootDigest: string): void {
  if (
    manifest.version !== 1 ||
    manifest.rootDigest !== rootDigest ||
    typeof manifest.displayName !== "string" ||
    !Array.isArray(manifest.files) ||
    manifest.fileCount !== manifest.files.length ||
    !Number.isSafeInteger(manifest.totalBytes) ||
    manifest.totalBytes < 0
  ) throw new Error("Project workspace manifest is invalid.");
  let totalBytes = 0;
  let largestFile = 0;
  let previous = "";
  for (const file of manifest.files) {
    if (
      !isValidRelativePath(file.path) ||
      isProtectedProjectPath(file.path) ||
      !/^[a-f0-9]{64}$/.test(file.sha256) ||
      !Number.isSafeInteger(file.size) ||
      file.size < 0 ||
      !Number.isSafeInteger(file.mode) ||
      file.mode < 0 ||
      file.mode > 0o777 ||
      file.path <= previous
    ) throw new Error("Project workspace manifest is invalid.");
    previous = file.path;
    totalBytes += file.size;
    largestFile = Math.max(largestFile, file.size);
  }
  if (totalBytes !== manifest.totalBytes)
    throw new Error("Project workspace manifest is invalid.");
  assertProjectWorkspaceLimits(manifest.files.length, largestFile, totalBytes);
}

function hash(bytes: Buffer): string {
  return createHash("sha256").update(bytes).digest("hex");
}

function isWithin(parent: string, child: string): boolean {
  const path = relative(parent, child);
  return path === "" || (path !== ".." && !path.startsWith(`..${sep}`) && !isAbsolute(path));
}

async function exists(path: string): Promise<boolean> {
  try {
    await lstat(path);
    return true;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return false;
    throw error;
  }
}
