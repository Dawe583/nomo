/**
 * Canonical JSON and the entry hash.
 *
 * Deliberately recursive. The prior art in the split out site's `_core.ts`
 * passed a replacer allowlist computed from top level keys, which
 * JSON.stringify then applied at every depth, so every nested value was
 * erased from the preimage while the entry still looked sealed. Tool call
 * arguments, snapshot descriptors and policy decisions are all nested by
 * nature, so the first real entry would have been unauthenticated.
 *
 * Canonical form: object keys sorted at every depth, no insignificant
 * whitespace, numbers in their shortest round tripping form. Two runtimes
 * hashing the same entry must agree byte for byte, which is what makes an
 * offline verifier possible at WP-13.
 */


const UTF8_DECODER = new TextDecoder("utf-8", { fatal: true });

/**
 * Decode ledger evidence strictly. Node's lossy `Buffer.toString("utf8")`
 * replaces malformed byte sequences with U+FFFD, so two different byte strings
 * can become the same parsed body while the digest and signature still pass.
 * JSON text is Unicode encoded as UTF-8; malformed UTF-8 is therefore not a
 * ledger encoding variant, it is a corrupt file.
 */
export function utf8Evidence(bytes: Uint8Array, label = "JSON evidence"): string {
  try {
    return UTF8_DECODER.decode(bytes);
  } catch {
    throw new Error(`${label} is not valid UTF-8`);
  }
}
const SORTED_PAIRS = (a: [string, unknown], b: [string, unknown]): number =>
  a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0;

/**
 * Depth ceiling for the recursive canonicaliser. A stack overflow would be a
 * RangeError with a V8 frame dump rather than a refusal with a name, and the
 * write path must fail with a message the caller can act on. Real intercepted
 * call bodies sit two or three levels deep; a thousand is already hostile.
 */
const MAX_DEPTH = 1000;

export function canonicalJson(value: unknown): string {
  return canonicalize(value, new WeakSet(), 0);
}

/**
 * Validate the two JSON lexical properties a hash-chain verifier cannot
 * recover after `JSON.parse` has erased them.
 *
 * A JavaScript parser collapses duplicate object keys before any verifier can
 * see them, and it rounds number lexemes into the nearest double. Both are
 * safe in an application that trusts its input, and neither is safe in a
 * ledger whose digest is supposed to detect edits to the bytes on disk: an
 * attacker can add a discarded first key, or change digits inside the rounding
 * bucket of a large number, while the parsed object and therefore the stored
 * digest stay byte-for-byte identical. NOMO's writers emit numbers through
 * `JSON.stringify`, so requiring the same shortest round-tripping spelling on
 * read rejects those edits without rejecting honest history.
 *
 * The refusal is deliberately lexical and carries no input text: a ledger
 * payload may contain secrets, and even a number can be an identifier an
 * operator did not mean to print into a terminal.
 */
export function assertJsonEvidenceLexemes(text: string, label = "JSON value"): void {
  let index = 0;

  const invalid = (): never => {
    throw new Error(`${label} is not valid JSON`);
  };
  const skipWhitespace = (): void => {
    while (
      text[index] === " " ||
      text[index] === "\t" ||
      text[index] === "\n" ||
      text[index] === "\r"
    )
      index += 1;
  };
  const parseString = (): string => {
    const start = index;
    if (text[index] !== '"') invalid();
    index += 1;
    while (index < text.length) {
      const code = text.charCodeAt(index);
      if (code === 0x22) {
        index += 1;
        return text.slice(start, index);
      }
      if (code < 0x20) invalid();
      if (code !== 0x5c) {
        index += 1;
        continue;
      }
      index += 1;
      if (index >= text.length) invalid();
      const escape = text[index];
      if (
        escape === '"' ||
        escape === "\\" ||
        escape === "/" ||
        escape === "b" ||
        escape === "f" ||
        escape === "n" ||
        escape === "r" ||
        escape === "t"
      ) {
        index += 1;
        continue;
      }
      if (escape !== "u") invalid();
      for (let digit = 1; digit <= 4; digit += 1) {
        if (!/^[0-9a-fA-F]$/.test(text[index + digit] ?? "")) invalid();
      }
      index += 5;
    }
    return invalid();
  };
  const parseLiteral = (literal: string): void => {
    if (!text.startsWith(literal, index)) invalid();
    index += literal.length;
  };
  const parseNumber = (): void => {
    const start = index;
    if (text[index] === "-") index += 1;
    if (text[index] === "0") {
      index += 1;
    } else if (text[index] !== undefined && text[index]! >= "1" && text[index]! <= "9") {
      index += 1;
      while (text[index] !== undefined && text[index]! >= "0" && text[index]! <= "9")
        index += 1;
    } else {
      invalid();
    }
    if (text[index] === ".") {
      index += 1;
      const firstDigit = index;
      while (text[index] !== undefined && text[index]! >= "0" && text[index]! <= "9")
        index += 1;
      if (index === firstDigit) invalid();
    }
    if (text[index] === "e" || text[index] === "E") {
      index += 1;
      if (text[index] === "+" || text[index] === "-") index += 1;
      const firstDigit = index;
      while (text[index] !== undefined && text[index]! >= "0" && text[index]! <= "9")
        index += 1;
      if (index === firstDigit) invalid();
    }
    const token = text.slice(start, index);
    const value = Number(token);
    if (!Number.isFinite(value) || JSON.stringify(value) !== token)
      throw new Error(`${label} carries a non-canonical or lossy number`);
  };
  const parseValue = (depth: number): void => {
    if (depth > MAX_DEPTH)
      throw new Error(`${label} nests deeper than ${MAX_DEPTH} levels`);
    skipWhitespace();
    const marker = text[index];
    if (marker === '"') {
      parseString();
      return;
    }
    if (marker === "{") {
      index += 1;
      const keys = new Set<string>();
      skipWhitespace();
      if (text[index] === "}") {
        index += 1;
        return;
      }
      for (;;) {
        skipWhitespace();
        const encodedKey = parseString();
        const key = JSON.parse(encodedKey) as string;
        if (keys.has(key))
          throw new Error(`${label} carries duplicate object keys`);
        keys.add(key);
        skipWhitespace();
        if (text[index] !== ":") invalid();
        index += 1;
        parseValue(depth + 1);
        skipWhitespace();
        if (text[index] === ",") {
          index += 1;
          continue;
        }
        if (text[index] === "}") {
          index += 1;
          return;
        }
        invalid();
      }
    }
    if (marker === "[") {
      index += 1;
      skipWhitespace();
      if (text[index] === "]") {
        index += 1;
        return;
      }
      for (;;) {
        parseValue(depth + 1);
        skipWhitespace();
        if (text[index] === ",") {
          index += 1;
          continue;
        }
        if (text[index] === "]") {
          index += 1;
          return;
        }
        invalid();
      }
    }
    if (marker === "t") return parseLiteral("true");
    if (marker === "f") return parseLiteral("false");
    if (marker === "n") return parseLiteral("null");
    parseNumber();
  };

  parseValue(0);
  skipWhitespace();
  if (index !== text.length) invalid();
}

/**
 * The seen set breaks reference cycles. A cycle in a tool argument would
 * otherwise recurse until the call stack dies and take the write path with
 * it, and the failure mode of a ledger in the write path must be a refusal
 * with a name, not a crash.
 */
function canonicalize(value: unknown, seen: WeakSet<object>, depth: number): string {
  if (depth > MAX_DEPTH)
    throw new TypeError(`ledger payload nests deeper than 1000 levels: depth ${depth}`);
  if (value === null) return "null";
  switch (typeof value) {
    case "undefined":
      throw new TypeError(`${String(value)} does not round trip through JSON`);
    case "number":
      if (!Number.isFinite(value))
        throw new TypeError(`${String(value)} does not round trip through JSON`);
      return JSON.stringify(value);
    case "string":
    case "boolean":
      return JSON.stringify(value);
    case "bigint":
      throw new TypeError(`bigint ${String(value)} does not round trip through JSON`);
    case "function":
    case "symbol":
      throw new TypeError(`${typeof value} does not round trip through JSON`);
    case "object": {
      if (seen.has(value as object))
        throw new TypeError("reference cycle in ledger payload");
      seen.add(value as object);
      try {
        if (Array.isArray(value)) {
          for (let index = 0; index < value.length; index += 1)
            if (!(index in value))
              throw new TypeError("sparse arrays do not round trip through JSON");
          return `[${value.map((item) => canonicalize(item, seen, depth + 1)).join(",")}]`;
        }
        const prototype = Object.getPrototypeOf(value);
        if (prototype !== Object.prototype && prototype !== null)
          throw new TypeError("class instances do not round trip through JSON");
        const entries = Object.entries(value as Record<string, unknown>);
        entries.sort(SORTED_PAIRS);
        return `{${entries
          .map(
            ([key, item]) =>
              `${canonicalize(key, seen, depth + 1)}:${canonicalize(item, seen, depth + 1)}`,
          )
          .join(",")}}`;
      } finally {
        seen.delete(value as object);
      }
    }
  }
  // Unreachable for values that passed typeof, and the type checker needs to
  // hear it: a canonicaliser that quietly returned undefined would hash the
  // string "undefined" into a chain entry that no other runtime can rebuild.
  throw new TypeError(`${typeof value} is not a JSON value`);
}

/**
 * The entry digest is sha256 over the canonical JSON of the body plus the
 * previous entry's full 64 character digest, domain separated with the
 * preimage version so a chain entry cannot be replayed as a different
 * format's entry. The digest is returned full length; truncation happens
 * only at a render boundary, never in the chain.
 */
export const ENTRY_DOMAIN = "void.ledger.entry.v1";

export async function entryHash(
  body: unknown,
  prevHash: string,
  sha256: (input: string) => Promise<string>,
): Promise<string> {
  if (!/^[0-9a-f]{64}$/.test(prevHash))
    throw new TypeError(
      `previous hash must be 64 lowercase hex characters, got ${JSON.stringify(prevHash)}`,
    );
  return sha256(`${ENTRY_DOMAIN}|${prevHash}|${canonicalJson(body)}`);
}

/** The digest of the very first entry's predecessor: the domain, all zeroes. */
export const GENESIS_PREV = "0".repeat(64);
