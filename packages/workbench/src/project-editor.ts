import { execFile } from "node:child_process";
import { promisify } from "node:util";
import type { ProjectWorkspace } from "./project-workspace.ts";
import { shareRedactSecrets } from "./share-redaction.ts";

export type EditorFile = {
  path: string;
  base: Buffer;
  draft: Buffer;
  ai?: Buffer;
};
export type EditorTarget = {
  path: string;
  first: number;
  last: number;
  digest: string;
};
export type EditorReview = {
  files: EditorFile[];
  prepare: (
    drafts: Buffer[],
  ) => Promise<{ message: string; apply: () => Promise<void> }>;
};
export type ProjectEditor = (
  files: readonly EditorFile[],
  mode: "edit" | "diff",
  readonly: boolean,
) => Promise<{ drafts: Buffer[]; selection?: string }>;

// Git only supplies history. Restrict patches to exact approved paths, including
// when a commit renamed a previously excluded file.
export async function gitReview(
  workspace: ProjectWorkspace,
): Promise<EditorFile[]> {
  const git = async (args: string[]) => {
    try {
      return (
        await promisify(execFile)(
          "git",
          [
            "--no-pager",
            "--literal-pathspecs",
            "-c",
            "color.ui=false",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
            ...args,
          ],
          {
            cwd: workspace.root,
            timeout: 4000,
            maxBuffer: 524288,
            env: {
              PATH: process.env.PATH,
              GIT_CONFIG_NOSYSTEM: "1",
              GIT_CONFIG_GLOBAL: "/dev/null",
              GIT_TERMINAL_PROMPT: "0",
              GIT_NO_LAZY_FETCH: "1",
            },
          },
        )
      ).stdout;
    } catch {
      throw new Error("Cannot read local Git history within the review limit.");
    }
  };
  const clean = (value: string) =>
    shareRedactSecrets(value).replace(
      /[\x00-\x08\x0b-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g,
      "?",
    );
  const allowed = new Set(workspace.manifest.files.map((f) => f.path));
  const log = await git(["log", "-10", "--format=%H %s", "HEAD"]);
  const files: EditorFile[] = [];
  for (const entry of log.trim().split("\n")) {
    const id = entry.split(" ")[0]!;
    if (!/^[a-f0-9]{40,64}$/.test(id)) continue;
    let patch = "No approved files changed.";
    try {
      const changed = await git([
        "diff-tree",
        "--root",
        "--no-commit-id",
        "-r",
        "--no-renames",
        "--name-only",
        "-z",
        id,
      ]);
      const paths = changed.split("\0").filter((p) => allowed.has(p));
      if (paths.length)
        patch = await git([
          "show",
          "--format=",
          "--no-ext-diff",
          "--no-textconv",
          "--no-renames",
          id,
          "--",
          ...paths,
        ]);
    } catch {
      patch = "Patch unavailable or exceeds the preview limit.";
    }
    files.push({
      path: id.slice(0, 9) + ".diff",
      base: Buffer.alloc(0),
      draft: Buffer.from(clean(entry + "\n\n" + patch)),
    });
  }
  if (!files.length) throw new Error("No local commits to review.");
  return files;
}
