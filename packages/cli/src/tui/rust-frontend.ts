import {openNeovim} from "./neovim.ts";
/**
 * Rust TUI frontend: the default `nomo tui` surface since the 2026-12-03 flip.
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
import { existsSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Workbench } from "../../../workbench/src/index.ts";
import type { WorkspaceTab } from "./workspace.ts";
import { createTuiTransportServer } from "../../../workbench/src/tui-transport-server.ts";

/** The crate root the binary search is relative to. Both profiles are probed
 * by `resolveRustBinary`, which picks the newer artifact rather than a fixed
 * profile order: an operator iterating on the crate expects a fresh
 * `cargo build` to win, and an installer's `--release` build must not be
 * shadowed by a stale debug binary left over from an earlier session. */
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
  ["config", "Resolved paths and flags"],
  ["cost", "Token usage and cost"],
  ["usage", "Model usage"],
  ["ledger", "Ledger chain evidence"],
  ["runs", "Run states and reconciliation"],
  ["documents", "Workspace documents and operations"],
  ["learned", "Rules mined from the verified chain"],
  ["harness scores", "Verified harness score detail"],
  ["harness list", "Lessons awaiting your approval"],
  ["harness style", "Compare style instructions on new conversations"],
  ["harness progress", "Corrections and refusals before and after lessons"],
  ["health", "Subsystem health"],
  ["tools", "Tool catalog with schemas"],
  ["models", "Open the model catalog picker"],
  ["model", "Set the default model for new sessions"],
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
  ["find", "Search the transcript"],
  ["approve", "Approve a pending hold"],
  ["deny", "Deny a pending hold"],
  ["history", "Document operation history"],
  ["keybindings", "Keybinding reference"],
  ["theme", "Inspect and switch color and symbol themes"],
  ["pet", "Terminal companion state"],
  ["discover", "Command catalog browser"],
  ["plan", "Plan-only prompting mode"],
  ["revoke-agent", "Revoke a local agent identity"],
] as const;

/** Cargo's executable suffix for the given platform. */
const executableSuffix = (platform: NodeJS.Platform): string =>
  platform === "win32" ? ".exe" : "";

/** Default build locations of the Rust client for the given executable suffix. */
export function rustBinaryPaths(
  root: string,
  suffix: string,
): { debug: string; release: string } {
  const name = `nomo-tui${suffix}`;
  return {
    debug: join(root, "target", "debug", name),
    release: join(root, "target", "release", name),
  };
}

/**
 * Locate the Rust client binary. `NOMO_TUI_RS_BIN` wins whenever it names an
 * existing file, including a file outside the crate tree. Otherwise both
 * cargo profiles are considered and the newer `mtimeMs` wins, because a
 * fixed debug-first order silently ran a stale debug build after a release
 * build, and a fixed release-first order silently ignored an operator's
 * fresh `cargo build`. An mtime tie goes to release: the optimized artifact
 * is the one an operator wants to run when both were produced together.
 *
 * `root` defaults to the checkout's crate root and exists for tests, which
 * need to point the search at a fixture tree.
 */
/** The prebuilt client a release package carries beside its bundle. */
function packagedRustBinary(): string | undefined {
  const binary = join(
    dirname(fileURLToPath(import.meta.url)),
    "..",
    "native",
    `${process.platform}-${process.arch}`,
    "nomo-tui",
  );
  return existsSync(binary) ? binary : undefined;
}

export function resolveRustBinary(
  env: NodeJS.ProcessEnv,
  root: string = crateRoot,
  suffix: string = executableSuffix(process.platform),
): string | undefined {
  const override = env.NOMO_TUI_RS_BIN;
  if (override) return existsSync(override) ? override : undefined;
  const { debug, release } = rustBinaryPaths(root, suffix);
  const hasDebug = existsSync(debug);
  const hasRelease = existsSync(release);
  if (!hasDebug && !hasRelease) return packagedRustBinary();
  if (!hasDebug) return release;
  if (!hasRelease) return debug;
  return statSync(release).mtimeMs >= statSync(debug).mtimeMs ? release : debug;
}

/** True when a binary exists, is named by the operator, or can be built here. */
export function rustFrontendBuildable(
  env: NodeJS.ProcessEnv,
  root: string = crateRoot,
): boolean {
  return Boolean(
    env.NOMO_TUI_RS_BIN ||
      resolveRustBinary(env, root) ||
      existsSync(join(root, "Cargo.toml")),
  );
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
    readonly initialView?: Exclude<WorkspaceTab, "chat" | "mcp">;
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
      : `no nomo-tui${executableSuffix(process.platform)} binary under ${crateRoot}/target; the installer and nomo update build it with cargo build --release in packages/tui-rs (--offline cannot work on a machine whose dependency cache is empty)`;
    throw new Error(
      `Rust frontend unavailable: ${reason}; or run with --frontend ts`,
    );
  }

  // stdin/stdout are the protocol pipes; stderr is inherited because the
  // child's diagnostics (and its stderr UI fallback) are operator-facing and
  // never protocol data. The child takes over the terminal itself through
  // /dev/tty, so this process must not touch the terminal at all while it runs.
  const args = options.initialView ? ["--view", options.initialView] : [];
  const child = spawn(binary, args, {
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
      projectEditor:openNeovim,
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
