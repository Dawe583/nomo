/**
 * Read-only view of the active class policy for GET /api/policy.
 *
 * The route reports what the loader the proxy uses (loadPolicy) makes of the
 * operator's policy file, plus the digest ledger attribution binds
 * (policyDigest), so an operator can compare the active rules with
 * attribution.policyDigest on a record. It never writes, never evaluates a
 * call and never returns file contents beyond the parsed rules.
 *
 * Spec: docs/specs/web-surfaces.md (PR #156), section A.5.
 */

import { readFile } from "node:fs/promises";

import { envValue } from "../../../packages/ledger/src/env-compat.ts";
import { loadPolicy, policyDigest } from "../../../packages/policy/src/index.ts";
import type { Rule } from "../../../packages/policy/src/index.ts";
import {
  DEFAULT_POLICY_PROFILE,
  resolvePolicyProfile,
} from "../../../packages/workbench/src/policy-profile.ts";

export type PolicyRuleView = {
  readonly index: number;
  readonly match: Rule["match"];
  readonly decision: Rule["decision"];
  readonly seconds?: number;
  readonly notify?: Rule["notify"];
  readonly rationale?: string;
};

export type PolicyView =
  | {
      readonly loaded: true;
      readonly version: number;
      readonly digest: string;
      readonly source: string;
      readonly profile: string | null;
      readonly rules: readonly PolicyRuleView[];
    }
  | {
      readonly loaded: false;
      readonly source: string | null;
      readonly profile: string | null;
      readonly error: string;
    };

function rulesView(rules: readonly Rule[]): PolicyRuleView[] {
  return rules.map((rule, index) => ({
    index,
    match: rule.match,
    decision: rule.decision,
    ...(rule.seconds === undefined ? {} : { seconds: rule.seconds }),
    ...(rule.notify === undefined ? {} : { notify: rule.notify }),
    ...(rule.rationale === undefined ? {} : { rationale: rule.rationale }),
  }));
}

/**
 * Without a profile, the active policy is the file NOMO_POLICY_PATH names,
 * which is the file the Workbench hands the proxy. With ?profile=<name>, the
 * named profile is resolved the way an agent profile resolves it: "default"
 * is the built-in policy, any other name is <name>.yaml beside the policy path.
 */
export async function readPolicyView(
  env: Readonly<NodeJS.ProcessEnv>,
  profile: string | null,
): Promise<PolicyView> {
  const policyPath = envValue(env, "NOMO_POLICY_PATH");
  if (profile !== null) {
    const resolved = resolvePolicyProfile(profile, policyPath);
    if (!resolved.ok)
      return {
        loaded: false,
        source: null,
        profile: resolved.name,
        error: resolved.reason,
      };
    return {
      loaded: true,
      version: resolved.policy.policy.version,
      digest: policyDigest(resolved.policy.policy),
      source: resolved.path,
      profile: resolved.name,
      rules: rulesView(resolved.policy.policy.rules),
    };
  }
  if (policyPath === undefined || policyPath === "")
    return {
      loaded: false,
      source: null,
      profile: null,
      error: "no policy file is configured; set NOMO_POLICY_PATH",
    };
  let text: string;
  try {
    text = await readFile(policyPath, "utf8");
  } catch {
    return {
      loaded: false,
      source: policyPath,
      profile: null,
      error: "the configured policy file could not be read",
    };
  }
  const loaded = loadPolicy(text);
  if (!loaded.ok)
    return {
      loaded: false,
      source: policyPath,
      profile: null,
      error: loaded.errors.join("; "),
    };
  return {
    loaded: true,
    version: loaded.policy.version,
    digest: policyDigest(loaded.policy),
    source: policyPath,
    profile: null,
    rules: rulesView(loaded.policy.rules),
  };
}
