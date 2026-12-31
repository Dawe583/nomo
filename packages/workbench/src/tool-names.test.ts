import assert from "node:assert/strict";
import { test } from "node:test";
import { decide } from "../../policy/src/decide.ts";
import { loadPolicy } from "../../policy/src/rules.ts";
import { canonicalToolName } from "../../policy/src/tool-names.ts";
import { validateAgentProfile } from "./agents.ts";
import { managedDocumentAdapter } from "./managed-documents.ts";
import {
  createWorkspace,
  executeWorkspaceTool,
  workspaceToolClass,
  workspaceTools,
} from "./workspace.ts";

test("no built-in tool is offered under a void_ name", () => {
  assert.deepEqual(
    workspaceTools.map((tool) => tool.name).filter((name) => name.startsWith("void_")),
    [],
  );
});

test("only our own renamed tools are translated", () => {
  assert.equal(canonicalToolName("void_workspace_delete"), "nomo_workspace_delete");
  assert.equal(canonicalToolName("void_harness_add"), "nomo_harness_add");
  assert.equal(canonicalToolName("void_invoice"), "void_invoice");
  assert.equal(canonicalToolName("nomo_workspace_read"), "nomo_workspace_read");
});

test("the old spelling still executes and keeps its class", () => {
  const written = executeWorkspaceTool(createWorkspace(), {
    id: "legacy",
    name: "void_workspace_write",
    arguments: { path: "a.md", content: "x" },
  });
  assert.equal(written.result.isError, undefined);
  assert.equal(written.state.files["a.md"], "x");
  assert.equal(workspaceToolClass("void_workspace_write"), "r1");
});

test("a saved profile that allowlists old names loads under the new ones", () => {
  const profile = validateAgentProfile({
    id: "writer",
    name: "Writer",
    systemPrompt: "",
    allowedTools: ["void_workspace_read", "nomo_workspace_read", "void_workspace_write"],
    policyProfile: "default",
    maxTurns: 2,
    maxContextTokens: 1000,
  });
  assert.deepEqual(profile.allowedTools, ["nomo_workspace_read", "nomo_workspace_write"]);
});

test("a deny rule matches across the rename in both directions", () => {
  for (const [written, called] of [
    ["void_workspace_delete", "nomo_workspace_delete"],
    ["nomo_workspace_delete", "void_workspace_delete"],
  ]) {
    const policy = loadPolicy(
      [
        "version: 1",
        "rules:",
        "  - match:",
        `      tool: ${written}`,
        "    decision: deny",
        "  - match: {}",
        "    decision: allow",
      ].join("\n"),
    );
    const decision = decide(policy, {
      tool: called!,
      workspace: "w",
      connector: "workspace",
      klass: "r1",
      blastRadius: 1,
    });
    assert.equal(decision.kind, "deny");
  }
});

test("a recovery journal written before the rename is still accepted", async () => {
  const adapter = managedDocumentAdapter({
    read: async () => createWorkspace(),
    verify: async () => true,
    commit: async () => {},
  });
  const preview = await adapter.preflight({
    id: "journal",
    name: "void_workspace_write",
    arguments: { path: "a.md", content: "x" },
    at: "2026-12-01T00:00:00.000Z",
  });
  assert.equal(preview.effect, "write");
});
