/**
 * Which standing style instruction gets corrected least, found from use.
 *
 * The operator writes up to three instructions and approves the exact set.
 * Each new conversation draws one of them, or none, by Thompson sampling, and
 * is scored once: 1 if the first follow-up is not a correction, 0 if it is or a
 * tool call was refused. A winner is only proposed. The operator activates it
 * by its digest, and it is dropped again if it does clearly worse than no
 * instruction. No model weights change. Off until started.
 */
import { existsSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { defineArms, type HarnessArm } from "./harness-arms.ts";
import { armsDigest, openBandit, readBandit, recordReward, sampleArm } from "./harness-bandit.ts";
import { activateSampledArm } from "./refine-trigger.ts";

export const STYLE_MAX_VARIANTS = 3;
export const STYLE_MAX_CHARACTERS = 300;
/** Scored conversations after which an undecided search gives up. */
export const STYLE_BUDGET = 200;
/** Scored conversations before an active winner can be reverted. */
export const STYLE_REVERT_MIN = 10;
/** How much higher the failure rate must be than with no instruction. */
export const STYLE_REVERT_MARGIN = 0.2;
/** Conversations each arm gets before sampling favours the leader. */
export const STYLE_WARMUP = 5;
const NONE = "none";

type State = {
  variants: string[];
  phase: "off" | "searching" | "proposed" | "nowinner" | "active" | "reverted";
  run: number;
  assigned: Record<string, string>;
  scored: string[];
  winner?: string;
  activeScore: { n: number; failed: number };
  rolledBack: string[];
};

const fresh = (): State => ({
  variants: [],
  phase: "off",
  run: 0,
  assigned: {},
  scored: [],
  activeScore: { n: 0, failed: 0 },
  rolledBack: [],
});

export type StyleStatus = {
  /** What `start` or `use` must name, empty when neither applies. */
  readonly digest: string;
  readonly notice: string;
  readonly lines: readonly string[];
};

export class StyleSearch {
  private readonly file: string;
  private readonly directory: string;
  private readonly random: () => number;
  constructor(directory: string, random: () => number = Math.random) {
    this.directory = directory;
    this.file = join(directory, "style-search.json");
    this.random = random;
  }

  private read(): State {
    if (!existsSync(this.file)) return fresh();
    return { ...fresh(), ...(JSON.parse(readFileSync(this.file, "utf8")) as Partial<State>) };
  }
  private write(state: State): void {
    writeFileSync(`${this.file}.tmp`, JSON.stringify(state), { mode: 0o600 });
    renameSync(`${this.file}.tmp`, this.file);
  }
  private history(state: State): string {
    return join(this.directory, `style-bandit-${state.run}.jsonl`);
  }
  private arms(state: State): readonly HarnessArm[] {
    return defineArms("promptPreamble", [
      { armId: NONE, value: "" },
      ...state.variants.map((value, index) => ({ armId: `v${index + 1}`, value })),
    ]);
  }
  private text(state: State, armId: string): string {
    return armId === NONE ? "" : (state.variants[Number(armId.slice(1)) - 1] ?? "");
  }

  /** The instruction this conversation runs with, "" for none. A conversation
   * that already had replies when the search started is left out of it. */
  instruction(sessionId: string, isNew: boolean): string {
    const state = this.read();
    if (state.phase === "active") {
      if (state.assigned[sessionId] !== state.winner) {
        state.assigned[sessionId] = state.winner!;
        this.write(state);
      }
      return this.text(state, state.winner!);
    }
    if (state.phase !== "searching") return "";
    let armId = state.assigned[sessionId];
    if (armId === undefined) {
      if (!isNew) return "";
      // Every arm, "none" included, gets a few conversations before sampling,
      // so the comparison never rests on one or two of them.
      const drawn = Object.values(state.assigned);
      const behind = this.arms(state)
        .map((arm) => ({ id: arm.armId, count: drawn.filter((id) => id === arm.armId).length }))
        .filter((arm) => arm.count < STYLE_WARMUP)
        .sort((a, b) => a.count - b.count)[0];
      armId =
        behind?.id ?? sampleArm(readBandit(this.history(state)), this.random) ?? NONE;
      state.assigned[sessionId] = armId;
      this.write(state);
    }
    return this.text(state, armId);
  }

  /** Score a conversation once. Returns a line to show when the phase changes. */
  record(sessionId: string, success: boolean): string | null {
    const state = this.read();
    const armId = state.assigned[sessionId];
    if (armId === undefined || state.scored.includes(sessionId)) return null;
    if (state.phase !== "searching" && state.phase !== "active") return null;
    state.scored.push(sessionId);
    let note: string | null = null;
    if (state.phase === "searching") {
      const result = recordReward(this.history(state), { armId, reward: success ? 1 : 0, tokens: 1 });
      if (result.stopReason) {
        const best = [...result.arms]
          .filter((arm) => arm.samples > 0)
          .sort((a, b) => b.alpha / (b.alpha + b.beta) - a.alpha / (a.alpha + a.beta))[0]!;
        if (result.stopReason === "separated" && best.armId !== NONE) {
          state.phase = "proposed";
          state.winner = best.armId;
          note = "A style instruction is doing better. See /harness style.";
        } else {
          state.phase = "nowinner";
          note = "Style search ended with no instruction beating none.";
        }
      }
    } else {
      state.activeScore.n += 1;
      if (!success) state.activeScore.failed += 1;
      const none = readBandit(this.history(state)).arms.find((arm) => arm.armId === NONE)!;
      // The posterior mean failure rate, which a handful of samples cannot
      // push to 0 or 1.
      const baseline = none.beta / (none.alpha + none.beta);
      const { n, failed } = state.activeScore;
      if (n >= STYLE_REVERT_MIN && failed / n > baseline + STYLE_REVERT_MARGIN) {
        state.rolledBack.push(this.arms(state).find((arm) => arm.armId === state.winner)!.digest);
        state.phase = "reverted";
        note = "Style instruction removed: it was corrected more often than none.";
      }
    }
    this.write(state);
    return note;
  }

  add(text: string): void {
    const state = this.read();
    if (state.phase === "searching" || state.phase === "active")
      throw new Error("Stop with /harness style off before changing the instructions.");
    const value = text.trim();
    if (!value || value.length > STYLE_MAX_CHARACTERS || /[\p{Cc}\p{Cf}]/u.test(value))
      throw new Error(`An instruction is 1 to ${STYLE_MAX_CHARACTERS} plain characters.`);
    if (state.variants.includes(value)) throw new Error("That instruction is already listed.");
    if (state.variants.length >= STYLE_MAX_VARIANTS)
      throw new Error(`At most ${STYLE_MAX_VARIANTS} instructions. /harness style clear starts over.`);
    this.write({ ...state, variants: [...state.variants, value], phase: "off" });
  }

  clear(): void {
    const state = this.read();
    this.write({ ...fresh(), run: state.run, rolledBack: state.rolledBack });
  }

  off(): void {
    this.write({ ...this.read(), phase: "off", assigned: {}, scored: [] });
  }

  /** The operator approves the exact set of instructions they were shown. */
  start(typed: string): void {
    const state = this.read();
    if (state.phase === "searching" || state.phase === "active") throw new Error("Already running.");
    if (state.variants.length === 0) throw new Error("Add an instruction first: /harness style add <text>");
    const arms = this.arms(state);
    if (typed !== armsDigest(arms)) throw new Error("Those are not the instructions shown. Run /harness style.");
    const next: State = {
      ...state,
      phase: "searching",
      run: state.run + 1,
      assigned: {},
      scored: [],
      winner: undefined,
      activeScore: { n: 0, failed: 0 },
    };
    openBandit(this.history(next), {
      arms,
      budgetTokens: STYLE_BUDGET,
      approval: { approvedBy: "operator", armsDigest: typed },
    });
    this.write(next);
  }

  use(typed: string): void {
    const state = this.read();
    if (state.phase !== "proposed") throw new Error("There is no proposed instruction to use.");
    const decision = activateSampledArm(this.arms(state), state.winner!, typed, new Set(state.rolledBack));
    if (!decision.activate) throw new Error(decision.reason);
    this.write({ ...state, phase: "active", assigned: {}, scored: [] });
  }

  status(): StyleStatus {
    const state = this.read();
    if (state.variants.length === 0)
      return {
        digest: "",
        notice: "Style search is off. Add up to 3 instructions to compare:\n/harness style add <text>",
        lines: [],
      };
    const arms = this.arms(state);
    const scores =
      state.run > 0 && state.phase !== "off" ? readBandit(this.history(state)).arms : [];
    const lines = arms.map((arm) => {
      const score = scores.find((item) => item.armId === arm.armId);
      const kept = score ? `: ${score.alpha - 1} of ${score.samples} not corrected` : "";
      return `${arm.armId}${kept}\n  ${this.text(state, arm.armId) || "(no instruction)"}`;
    });
    const notices: Record<State["phase"], string> = {
      off: "Not running. /harness style start approves these and begins.",
      searching: "Comparing on new conversations. It needs many before it can pick.",
      proposed: `${state.winner} is ahead. /harness style use applies it.`,
      nowinner: "No instruction clearly beat none. /harness style start tries again.",
      active: `${state.winner} is applied: ${state.activeScore.n - state.activeScore.failed} of ${state.activeScore.n} not corrected since.`,
      reverted: `${state.winner} was removed: corrected more often than no instruction.`,
    };
    const digest =
      state.phase === "proposed"
        ? arms.find((arm) => arm.armId === state.winner)!.digest
        : state.phase === "searching" || state.phase === "active"
          ? ""
          : armsDigest(arms);
    return { digest, notice: notices[state.phase], lines: lines.flatMap((line) => line.split("\n")) };
  }
}
