import { homedir } from 'node:os';
import { join } from 'node:path';
import { loadPending, writeDecision } from '../../../packages/policy/src/approvals.ts';
import type { ApprovalBroker } from './server.ts';

/**
 * The only operator identity the loopback control plane can derive. It
 * enforces a loopback peer, a local Host and same-origin requests, and has no
 * user-to-user authentication, so a name in the request body is a caller
 * label, not a verified principal. The server substitutes this label only for
 * a loopback decision; a remote-token caller keeps its own label and is never
 * presented as a verified local operator.
 */
export const LOCAL_OPERATOR_IDENTITY = 'local-operator';

/** Queue decisions for the existing proxy; never create a second broker that
 * would overwrite its pending state or claim a held call has been released. */
export function localApprovals(env: Readonly<NodeJS.ProcessEnv>): ApprovalBroker {
  const workspace = env.NOMO_WORKSPACE ?? 'default';
  if (!/^[A-Za-z0-9_-]+$/.test(workspace)) throw new Error('invalid approval workspace');
  const dir = env.NOMO_APPROVALS_DIR ?? join(homedir(), '.nomo', 'approvals', workspace);
  return {
    listPending() {
      try { return loadPending(dir).filter(record => record.expiresAt > Date.now()); }
      catch (error) {
        if ((error as NodeJS.ErrnoException).code === 'ENOENT') return [];
        throw error;
      }
    },
    decide(id, decision) {
      // The HTTP edge already normalized a loopback decision to
      // LOCAL_OPERATOR_IDENTITY; this adapter records what it was handed
      // rather than inventing a second identity claim.
      writeDecision(dir, id, decision);
      return { queued: true };
    },
  };
}
