/**
 * Reject only impossible substring matches before the exact IDF/scoring pass.
 * Each matching term must have every four-code-unit window in some field.
 * Hash collisions only keep extra candidates; they cannot create a hit.
 */
type Fields = { readonly title: string; readonly content: string; readonly identifier: string };
type Probe<T> = (a: number, b: number, c: number, d: number) => T;
type Screen = { add: Probe<void>; possible: Probe<number> };
type Terms = ReadonlyMap<string, number>;

// Source and reproducible build: packages/harness-rs/screen.rs. No imports.
// Kept inline so the bundled CLI needs no native install or filesystem lookup.
const WASM = "AGFzbQEAAAABEAJgBH9/f38AYAR/f39/AX8DAwIAAQUEAQEBAQYGAX8BQQALBxsDBm1lbW9yeQIAA2FkZAAACHBvc3NpYmxlAAEKggECRQAgA0EQdCACckH3lK+veGwgAUEQdCAAckGx893xeWxzIgFBE3ZB/D9xIgAgACgCgICAgABBASABQRB2dHI2AoCAgIAACzoAIANBEHQgAnJB95Svr3hsIAFBEHQgAHJBsfPd8XlscyIBQRN2Qfw/cSgCgICAgAAgAUEQdnZBAXEL";

// Node-only builds omit lib.dom, so describe just the needed runtime surface.
type Wasm = {
  Module: new (bytes: Uint8Array) => object;
  Instance: new (module: object) => { exports: Screen };
};
let compiled: object | undefined;
const screens = new WeakMap<readonly Fields[], Screen>();

function index(text: string, add: Probe<void>) {
  for (let i = 3; i < text.length; i++)
    add(text.charCodeAt(i - 3), text.charCodeAt(i - 2), text.charCodeAt(i - 1), text.charCodeAt(i));
}

function candidate(text: string, possible: Probe<number>): boolean {
  // Long repeated terms do not need a full second scan. A shorter prefix
  // can only retain extra candidates, never reject a real match.
  const end = Math.min(text.length, 32);
  for (let i = 3; i < end; i++)
    if (!possible(text.charCodeAt(i - 3), text.charCodeAt(i - 2), text.charCodeAt(i - 1), text.charCodeAt(i)))
      return false;
  return true;
}

// Skip small and dense queries: a screen that rejects nothing is all cost.
// Fields are the private, immutable lowered text of one ranking-cache entry.
function worthwhile(texts: readonly Fields[], terms: Terms): boolean {
  if (terms.size < 48 || texts.length < 8 || texts.length * terms.size < 3000) return false;
  let units = 0;
  for (const { title, content, identifier } of texts) {
    units += title.length + content.length + identifier.length;
    if (units > 65_536) return false;
  }
  let sampled = 0;
  for (const term of terms.keys()) {
    if (term.length >= 4 && !texts.some((t) =>
      t.title.includes(term) || t.content.includes(term) || t.identifier.includes(term))) return true;
    if (++sampled === 8) break;
  }
  return false;
}

export function screenTerms(texts: readonly Fields[], terms: Terms): Terms {
  if (!worthwhile(texts, terms)) return terms;
  try {
    let screen = screens.get(texts);
    if (screen === undefined) {
      const wasm = (globalThis as typeof globalThis & { WebAssembly: Wasm }).WebAssembly;
      compiled ??= new wasm.Module(Buffer.from(WASM, "base64"));
      const created = new wasm.Instance(compiled).exports as Screen;
      for (const { title, content, identifier } of texts) {
        index(title, created.add);
        index(content, created.add);
        index(identifier, created.add);
      }
      screens.set(texts, created);
      screen = created;
    }
    const kept = new Map<string, number>();
    for (const [term, weight] of terms)
      if (candidate(term, screen.possible)) kept.set(term, weight);
    return kept;
  } catch {
    // When a runtime disallows Wasm, the original exact path remains complete.
    return terms;
  }
}
