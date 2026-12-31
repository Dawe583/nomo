/**
 * Spot an operator correcting the agent in plain chat.
 *
 * A match only ever becomes a pending proposal quoting the operator's own
 * words. Nothing reaches a prompt until the exact digest is approved, so a
 * false positive costs one line to reject. No model is called here.
 */
export const CORRECTION_SUMMARY = "Correction from chat";
const MAX_CORRECTION_CHARACTERS = 400;

/** An instruction meant to outlast this turn, wherever it sits. */
const STANDING =
  /(?<!\p{L})(from now on|next time|remember (that|to)|don'?t ever|od teďka?|příště|(za)?pamatuj si|vždycky|always (use|answer|reply|write|respond|ask|check|keep)|never (use|answer|reply|write|respond|delete|touch|add|push)|vždy (piš|odpovídej|používej)|nikdy (ne\p{L}+))(?!\p{L})/iu;

/** A reply that opens by saying the previous answer was wrong. */
const REBUTTAL =
  /^\s*(no[,.!]|nope\b|wrong\b|that'?s (wrong|not (right|what))|not like that|ne[,.!]|špatně|tak ne(?!\p{L})|to není (správně|ono))/iu;

export function correctionText(message: string, answered: boolean): string | null {
  const text = message.replace(/\s+/g, " ").trim();
  if (text.length < 8 || text.length > MAX_CORRECTION_CHARACTERS) return null;
  if (STANDING.test(text)) return text;
  return answered && REBUTTAL.test(text) ? text : null;
}
