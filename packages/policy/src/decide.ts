/**
 * The decider, WP-05. A classified call and a loaded policy in, one of
 * three decisions out, first rule wins.
 *
 * The inputs are already separated by ownership: the class and the blast
 * radius come from the registry side, the rule file from the operator, and
 * this module matches one against the other without knowing how either was
 * produced. That is the seam that lets the proxy stay dumb about policy and
 * the policy stay dumb about transports.
 */

import { canonicalToolName } from "./tool-names.ts";
import { UNMATCHED_DECISION, UNKNOWN_CLASS, type MatchKey } from "./grammar.ts";
import type { BlastRadiusCondition, LoadedPolicy, Rule, RuleMatch } from "./rules.ts";

/** The call, as the registry and the proxy see it. */
export type PolicyCall = {
  /** The registry entry id, for example aws.s3.object.delete. */
  readonly tool: string;
  /** The connector of the intercepted server, for example s3 or postgres. */
  readonly connector: string;
  /** The workspace tag the proxy was started with, if any. */
  readonly workspace: string | undefined;
  /** The reversibility class the evaluator decided, or the assumed worst. */
  readonly klass: string;
  /** Rows, files or objects the intercepted call would touch. */
  readonly blastRadius: number | undefined;
  /**
   * True when the registry could not classify the call and the klass is the
   * assumed worst. An allow rule never matches such a call unless the rule
   * explicitly lists the unknown class, so a broad allow cannot authorize
   * what classification could not prove. Deny and hold rules still match.
   */
  readonly unclassified?: boolean;
};

/** The resolved action for a call. */
export type PolicyDecision =
  | {
      readonly kind: "allow";
      /**
       * The rule that authorized the call. First match wins, so an allow
       * names exactly one rule, and an authorization is the record that most
       * needs one: a denial hurts nobody downstream, an allowed r3 delete
       * does. Absent only where a host synthesised an allow without asking a
       * policy file, which is why it is not silently read as rule zero.
       */
      readonly ruleIndex?: number;
      /** Absent means the rule states no rationale. "" is a stated one. */
      readonly rationale?: string;
    }
  | {
      readonly kind: "deny";
      readonly ruleIndex: number;
      readonly rationale: string | undefined;
    }
  | {
      readonly kind: "hold";
      readonly ruleIndex: number;
      readonly seconds: number;
      readonly notify: readonly string[];
      readonly rationale: string | undefined;
    }
  | {
      /** No rule matched: possible only in a file that passed validation but was replaced between load and call. */
      readonly kind: "unmatched";
      readonly decision: typeof UNMATCHED_DECISION;
    };

function matchesOne(rule: Rule, call: PolicyCall): boolean {
  const entries = Object.entries(rule.match as RuleMatch);
  for (const [rawKey, rawValue] of entries) {
    const key = rawKey as MatchKey;
    // An undefined call side never matches: an unknown value is a
    // non-match, not a match-everything, which keeps an unspecified
    // workspace from widening a rule the operator wrote narrowly.
    switch (key) {
      case "class":
        if (!classMatches(rule, rawValue, call)) return false;
        break;
      case "tool":
        if (!toolMatches(rawValue, call.tool)) return false;
        break;
      case "connector":
        if (!valueMatches(rawValue, call.connector)) return false;
        break;
      case "workspace":
        if (call.workspace === undefined) return false;
        if (!valueMatches(rawValue, call.workspace)) return false;
        break;
      case "blast_radius": {
        if (!radiusMatches(rawValue, call.blastRadius)) return false;
        break;
      }
    }
  }
  return true;
}

/**
 * One of the four frozen comparators, per the decision log's policy
 * format. An unknown call side never matches: the loader already rejected
 * anything but exactly one operator, so a rule reaching this function has
 * a threshold to compare against and a non-match is the fail-closed side.
 *
 * The radius itself is held to the measured-count contract before any
 * comparison runs: only a nonnegative safe integer is a measurement. A
 * negative radius would satisfy every lt and lte rule, reading an absurd
 * input as a small one, which is exactly the widening the contract exists
 * to prevent, and a non-finite or fractional one is corruption, not a
 * count. None of them may authorize anything.
 */
function radiusMatches(rawValue: unknown, radius: number | undefined): boolean {
  if (radius === undefined) return false;
  if (!Number.isSafeInteger(radius) || radius < 0) return false;
  const condition = rawValue as BlastRadiusCondition;
  if ("lt" in condition) return radius < condition.lt;
  if ("lte" in condition) return radius <= condition.lte;
  if ("gt" in condition) return radius > condition.gt;
  return radius >= condition.gte;
}

/**
 * The measured reversibility vocabulary. The registry speaks exactly these
 * four classes and the grammar validates rules against the same set, so a
 * call carrying anything else was never classified: either the caller forgot
 * the unclassified flag or the value is not a measurement at all. The decider
 * is the chokepoint every consumer shares, and a consumer can pass a raw
 * vocabulary value without the flag - the recovery runtime's observations can
 * literally carry the class "unknown" - so the flag alone is not the whole
 * defence: an unmeasured class is an unclassified call here whatever the
 * caller claimed.
 */
const MEASURED_CLASSES: readonly string[] = ["r0", "r1", "r2", "r3"];

/**
 * A rule written for `void_workspace_delete` must keep denying the same tool
 * after its rename, so both sides are compared under the current spelling.
 */
function toolMatches(expected: unknown, actual: string): boolean {
  const name = (value: unknown) =>
    typeof value === "string" ? canonicalToolName(value) : value;
  return valueMatches(
    Array.isArray(expected) ? expected.map(name) : name(expected),
    canonicalToolName(actual),
  );
}

function valueMatches(expected: unknown, actual: string): boolean {
  if (Array.isArray(expected)) return expected.includes(actual);
  if (typeof expected === "number") return String(expected) === actual;
  return expected === actual;
}

/**
 * Class comparison for one rule. Allow keeps its strict measured-class path:
 * unclassified calls are handled only by the explicit unknown opt-in branch in
 * `decide`. Deny and hold are fail-closed for the two canonical unknown
 * spellings: the proxy carries `klass: "r3"` plus the unclassified flag,
 * while recovery observations can carry the literal class "unknown" without
 * the flag. Those spellings match both the worst measured class and the
 * explicit unknown class. Arbitrary garbage does not get this normalization:
 * it must fall to the catch-all rather than borrow a measured class rule.
 */
function classMatches(rule: Rule, rawValue: unknown, call: PolicyCall): boolean {
  if (
    rule.decision !== "allow" &&
    (call.unclassified === true || call.klass === UNKNOWN_CLASS)
  )
    return (
      valueMatches(rawValue, "r3") ||
      valueMatches(rawValue, UNKNOWN_CLASS)
    );
  return valueMatches(rawValue, call.klass);
}

/**
 * An allow rule opts into unclassified calls only by naming the unknown
 * class explicitly. A bare catch-all, a tool pin, or a class list of only
 * r0 to r3 never counts, because each of those would otherwise let the R3
 * substitution silently authorize what the registry could not classify.
 */
function ruleOptsIntoUnknown(rule: Rule): boolean {
  return classOptsIntoUnknown((rule.match as RuleMatch).class);
}

function classOptsIntoUnknown(rawValue: unknown): boolean {
  if (typeof rawValue === "string") return rawValue === UNKNOWN_CLASS;
  if (Array.isArray(rawValue))
    return (rawValue as readonly unknown[]).includes(UNKNOWN_CLASS);
  return false;
}

/**
 * Every match key except class, checked the same way as the shared matcher.
 * The class key is already satisfied by the unknown opt-in above, so it is
 * skipped here rather than compared against the assumed klass.
 */
function matchesExceptClass(rule: Rule, call: PolicyCall): boolean {
  const entries = Object.entries(rule.match as RuleMatch);
  for (const [rawKey, rawValue] of entries) {
    const key = rawKey as MatchKey;
    switch (key) {
      case "class":
        break;
      case "tool":
        if (!toolMatches(rawValue, call.tool)) return false;
        break;
      case "connector":
        if (!valueMatches(rawValue, call.connector)) return false;
        break;
      case "workspace":
        if (call.workspace === undefined) return false;
        if (!valueMatches(rawValue, call.workspace)) return false;
        break;
      case "blast_radius": {
        if (!radiusMatches(rawValue, call.blastRadius)) return false;
        break;
      }
    }
  }
  return true;
}

/**
 * First match wins. The rules came validated from the loader, so the
 * catch-all is the last one; an unmatched call here means the file was
 * replaced mid-flight, and the unmatched decision is the fail-closed
 * answer that tells the operator their file changed under them.
 */
export function decide(policy: LoadedPolicy, call: PolicyCall): PolicyDecision {
  if (!policy.ok)
    throw new TypeError(
      "decide requires a validated policy; a broken file is the caller's deny path",
    );
  for (let index = 0; index < policy.policy.rules.length; index += 1) {
    const rule = policy.policy.rules[index]!;
    if (
      rule.decision === "allow" &&
      (call.unclassified === true || !MEASURED_CLASSES.includes(call.klass))
    ) {
      // The klass is the assumed worst, never a measured class, so klass
      // comparison would let any broad allow authorize it. Only an explicit
      // unknown opt-in matches, with the remaining keys checked normally.
      if (!ruleOptsIntoUnknown(rule)) continue;
      if (!matchesExceptClass(rule, call)) continue;
      return { kind: "allow", ruleIndex: index, rationale: rule.rationale };
    }
    if (!matchesOne(rule, call)) continue;
    if (rule.decision === "allow")
      return { kind: "allow", ruleIndex: index, rationale: rule.rationale };
    if (rule.decision === "deny")
      return { kind: "deny", ruleIndex: index, rationale: rule.rationale };
    return {
      kind: "hold",
      ruleIndex: index,
      seconds: rule.seconds!,
      notify: rule.notify ?? ["cli"],
      rationale: rule.rationale,
    };
  }
  return { kind: "unmatched", decision: UNMATCHED_DECISION };
}
