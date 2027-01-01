/**
 * One writer at a time across processes. Two NOMO processes on one workspace
 * (two agents, or a proxy and a CLI command) otherwise read the same chain head
 * and append two records with the same seq, and the ledger stops verifying.
 *
 * The lock is a file created with O_EXCL that names its owner. A lock whose
 * owner died is broken; a lock whose owner cannot be judged (another host, an
 * unreadable file) is never broken, and the append fails with the path to remove.
 */

import { randomUUID } from "node:crypto";
import { open, readFile, unlink } from "node:fs/promises";
import { hostname } from "node:os";

// How long one holder may keep the lock, not how long a caller may queue. On
// Windows an append starts PowerShell several times for its ACL checks, so a
// healthy holder keeps the lock for seconds.
const WAIT_LIMIT_MS = process.platform === "win32" ? 60_000 : 10_000;

const code = (error: unknown): string | undefined => (error as NodeJS.ErrnoException).code;

async function create(path: string, owner: string): Promise<boolean> {
  let handle;
  try {
    handle = await open(path, "wx", 0o600);
  } catch (error) {
    // Windows answers EPERM while a just-removed file is still being deleted.
    if (code(error) === "EEXIST" || (process.platform === "win32" && code(error) === "EPERM")) return false;
    throw error;
  }
  try {
    await handle.writeFile(owner);
  } catch (error) {
    await unlink(path).catch(() => {});
    throw error;
  } finally {
    await handle.close();
  }
  return true;
}

async function read(path: string): Promise<string | null> {
  try {
    return await readFile(path, "utf8");
  } catch {
    return null;
  }
}

/** True only for an owner on this host whose process no longer exists. */
function isDead(owner: string): boolean {
  const [host, pid] = owner.split("\n");
  if (host !== hostname() || !/^[1-9][0-9]*$/.test(pid ?? "")) return false;
  try {
    process.kill(Number(pid), 0);
    return false;
  } catch (error) {
    return code(error) === "ESRCH";
  }
}

/** Windows can refuse a removal for a moment while a scanner has the file open. */
async function release(path: string): Promise<void> {
  for (let attempt = 0; attempt < 10; attempt += 1) {
    try {
      return await unlink(path);
    } catch (error) {
      if (code(error) === "ENOENT") return;
      await new Promise((done) => setTimeout(done, 10 * (attempt + 1)));
    }
  }
}

/**
 * Removes a dead owner's lock. A second file makes sure only one process does
 * it: two of them unlinking at once could delete the lock the first one had
 * already taken over.
 */
async function breakDead(path: string, owner: string): Promise<void> {
  const breaker = `${path}.break`;
  if (!(await create(breaker, owner))) return;
  try {
    const current = await read(path);
    if (current !== null && isDead(current)) await unlink(path);
  } finally {
    await unlink(breaker);
  }
}

export async function withFileLock<T>(
  path: string,
  run: () => Promise<T>,
  waitLimitMs = WAIT_LIMIT_MS,
): Promise<T> {
  const owner = `${hostname()}\n${process.pid}\n${randomUUID()}`;
  // The clock restarts each time the lock changes hands: a queue that is moving
  // is not a stuck lock, however long it is.
  let deadline = Date.now() + waitLimitMs;
  let holder: string | null = null;
  while (!(await create(path, owner))) {
    const current = await read(path);
    if (current !== null && isDead(current)) await breakDead(path, owner);
    if (current !== null && current !== holder) {
      if (holder !== null) deadline = Date.now() + waitLimitMs;
      holder = current;
    }
    if (Date.now() > deadline) {
      throw new Error(
        `ledger is locked by another process; if none is running, remove ${path} and ${path}.break`,
      );
    }
    await new Promise((done) => setTimeout(done, 2 + Math.random() * 8));
  }
  try {
    return await run();
  } finally {
    // The record is already written; a failed removal shows up as a named lock error next time.
    await release(path);
  }
}
