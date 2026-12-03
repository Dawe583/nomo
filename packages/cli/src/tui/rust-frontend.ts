/**
 * Rust TUI frontend — the default `nomo tui` surface since the 2026-12-03 flip.
 *
 * The Node process keeps owning the workbench lifecycle. The Rust child owns
 * the terminal: it reads keystrokes and paints through `/dev/tty` while its
 * stdin/stdout pipes carry the versioned R0 NDJSON protocol between it and
 * the production transport server running here. Neither stream ever mixes
 * protocol bytes with terminal bytes because the child never writes escape
 * sequences to stdout, that is a documented crate invariant, and the
 * integration proof in rs4 tests it from the outside.
 *
 * Trust boundary: the child is the operator's own process, so there is no
 * authentication. There is exactly one client per server instance; the child
 * exiting ends the session, and the server closing the pipes makes the child
 * exit on its own.
 */
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Workbench } from "../../../workbench/src/index.ts";
import { createTuiTransportServer } from "../../../workbench/src/tui-transport-server.ts";

/** Debug builds first: an operator iterating on the crate expects `cargo
 * build` output to be picked up without a release build. The release path is
 * the fallback for a machine that only built once. */
const crateRoot = join(
  dirname(fileURLToPath(import.meta.url)),
  "..",
  "..",
  "..",
  "tui-rs",
);

/**
 * The command catalog the Rust client implements. The wire palette exists so
 * the client palette panel lists exactly what its slash interception can run,
 * passing the TypeScript TUI_COMMANDS registry here would advertise sixty
 * commands the client honestly refuses. Kept in lockstep with the client's
 * slash catalog by review, not by import: the crates cannot share source.
 */
const RUST_PALETTE = [
  ["new", "New conversation"],
  ["clear", "Start fresh and retain history"],
  ["stop", "Stop run"],
  ["sessions", "Open conversation history"],
  ["approvals", "Pending decisions"],
  ["help", "All commands"],
  ["bottom", "Follow latest messages"],
  ["chat", "Return to chat"],
  ["exit", "Save and quit"],
  ["quit", "Save and quit"],
  ["status", "Connection, session and usage detail"],
  ["cost", "Token usage and cost"],
  ["usage", "Model usage"],
  ["ledger", "Ledger chain evidence"],
  ["runs", "Run states and reconciliation"],
  ["documents", "Workspace documents and operations"],
  ["learned", "Rules mined from the verified chain"],
  ["harness", "Harness review and score detail"],
  ["health", "Subsystem health"],
  ["tools", "Tool catalog with schemas"],
 ["model", "Choose the model for new sessions"],
  ["memory", "Retained local history"],
  ["context", "Session context composition"],
  ["policy", "Connector consent and tool policy"],
  ["permissions", "Connector consent and tool policy"],
  ["projects", "Persisted project catalog"],
  ["project", "Select a project for new conversations"],
  ["agent", "Select an agent profile for new conversations"],
  ["settings", "Harness settings"],
  ["undo", "Undo a workspace operation"],
  ["rename", "Rename the active session"],
  ["archive", "Archive the active session"],
  ["compact", "Compact conversation context"],
  ["export", "Export session ledger, chat or document"],
  ["share", "Export a redacted session share preview"],
  ["rewind", "Plan recovery for operation ids"],
 ["todos", "Show the session task checklist"],
 ["expand", "Expand tool activity detail"],
  ["recovery", "Read recovery job status"],
  ["queue", "Inspect the queued prompt"],
  ["cancel", "Cancel the queued prompt"],
  ["resume", "Resume a conversation by number or id"],
  ["open", "Open a conversation by number or id"],
  ["branch", "Branch the conversation at a transcript seq"],
  ["retry", "Retry the last message in a new branch"],
  ["diff", "Review the first outstanding document change"],
  ["diff-next", "Step to the next outstanding change"],
  ["edit", "Edit the selected document"],
  ["filter", "Filter list rows (bare clears)"],
  ["verify", "Open the ledger verification surface"],
  ["document", "Inspect a document"],
  ["find", "Search the transcript"],
  ["approve", "Approve a pending hold"],
  ["deny", "Deny a pending hold"],
  ["history", "Document operation history"],
  ["keybindings", "Keybinding reference"],
  ["theme", "Render symbol presets"],
  ["pet", "Terminal companion state"],
  ["discover", "Command catalog browser"],
  ["plan", "Plan-only prompting mode"],
  ["revoke-agent", "Revoke a local agent identity"],
] as const;

function resolveRustBinary(env: NodeJS.ProcessEnv): string | undefined {
  const override = env.NOMO_TUI_RS_BIN;
  if (override) return existsSync(override) ? override : undefined;
  for (const profile of ["debug", "release"]) {
    const candidate = join(crateRoot, "target", profile, "nomo-tui");
    if (existsSync(candidate)) return candidate;
  }
  return undefined;
}

export type RustFrontendResult = {
  /** The exit code the CLI should return. Settles when the child exits. */
  readonly code: Promise<number>;
  /** End the frontend: close the transport, terminate the child if needed. */
  readonly close: () => void;
};

/** Spawn the Rust client against a live workbench. Resolves synchronously
 * once the child exists; the returned `code` promise settles when the child
 * exits. Callers must `close()` on their own shutdown path so a workbench
 * that ends first never leaves a terminal-owning orphan behind. */
export function runRustFrontend(
  app: Workbench,
  env: NodeJS.ProcessEnv,
  options: {
    readonly initialSessionId?: string;
    readonly projectOffer?: {
      readonly root: string;
      readonly skills: readonly {
        id: string;
        path: string;
        content: string;
        actualHash: string;
        lockedHash: string;
        drifted: boolean;
      }[];
      readonly sandbox: string;
    };
  } = {},
): RustFrontendResult {
  const binary = resolveRustBinary(env);
  if (!binary) {
    const reason = env.NOMO_TUI_RS_BIN
      ? `NOMO_TUI_RS_BIN points at ${env.NOMO_TUI_RS_BIN}, which does not exist`
      : `no nomo-tui binary under ${crateRoot}/target; the installer and nomo update build it with cargo build --release in packages/tui-rs (--offline cannot work on a machine whose dependency cache is empty)`;
    throw new Error(
      `Rust frontend unavailable: ${reason}; or run with --frontend ts`,
    );
  }

  // stdin/stdout are the protocol pipes; stderr is inherited because the
  // child's diagnostics (and its stderr UI fallback) are operator-facing and
  // never protocol data. The child takes over the terminal itself through
  // /dev/tty, so this process must not touch the terminal at all while it runs.
  const child = spawn(binary, [], {
    stdio: ["pipe", "pipe", "inherit"],
    env: { ...env },
  });
  if (!child.stdin || !child.stdout)
    throw new Error("Rust frontend spawn did not yield protocol pipes");

  const server = createTuiTransportServer(
    app,
    {
      input: child.stdout,
      output: child.stdin,
    },
    {
      palette: RUST_PALETTE.map(([command, description]) => ({
        command,
        description,
      })),
      ...(options.initialSessionId === undefined
        ? {}
        : { initialSessionId: options.initialSessionId }),
      ...(options.projectOffer === undefined
        ? {}
        : { projectOffer: options.projectOffer }),
    },
  );

  // Casted rather than plain `Promise.withResolvers`: this package compiles
  // against lib es2022, where the typed declaration does not exist. Node 24
  // implements it, so the runtime shape is the standard one.
  const { promise: code, resolve: settle } = (
    Promise as PromiseConstructor & {
      withResolvers<T>(): {
        promise: Promise<T>;
        resolve(value: T | PromiseLike<T>): void;
      };
    }
  ).withResolvers<number>();
  child.once("error", () => settle(1));
  child.once("exit", (exitCode, signal) => {
    server.close();
    settle(exitCode ?? (signal ? 1 : 0));
  });

  const close = () => {
    server.close();
    if (child.exitCode === null && !child.killed) child.kill();
  };

  return { code, close };
}
