import test, { describe } from "node:test";
import assert from "node:assert/strict";

import { HoldQueue } from "../hold.ts";
import {
  renderQueue,
  renderHold,
  keyToRelease,
  decideKeypress,
} from "./cli.ts";

const call = {
  tool: "postgres.row.delete",
  klass: "r1",
  blastRadius: 41883,
  ruleIndex: 2,
  rationale: "visible damage, a human looks first",
  args: {},
  notify: ["cli"],
};

describe("the CLI approval channel", () => {
  test("the queue renders oldest first with the seconds left", async () => {
    const queue = new HoldQueue();
    const first = queue.hold(call, 120);
    const second = queue.hold({ ...call, tool: "slack.chat.post_message", blastRadius: undefined }, 120);
    const now = Date.now();
    const view = renderQueue(queue, now);
    assert.equal(view.lines.length, 2);
    assert.ok(view.lines[0]!.includes("postgres.row.delete"));
    assert.ok(view.lines[1]!.includes("unknown"));
    assert.ok(view.lines[0]!.includes("h0001"));
    queue.close();
    await Promise.allSettled([first, second]);
  });

  test("y approves, n denies, anything else decides nothing", () => {
    assert.deepEqual(keyToRelease("y"), { kind: "approved" });
    assert.deepEqual(keyToRelease("n"), { kind: "denied", by: "cli" });
    assert.equal(keyToRelease("q"), null);
    assert.equal(keyToRelease(""), null);
  });

  test("a keypress resolves the row it names", async () => {
    const queue = new HoldQueue();
    const waiting = queue.hold(call, 120);
    const view = renderQueue(queue);
    assert.equal(decideKeypress(queue, view, "n", 0), true);
    const resolution = await waiting;
    assert.equal(resolution.outcome.kind, "released");
    if (resolution.outcome.kind === "released")
      assert.equal(resolution.outcome.release.kind, "denied");
  });

  test("a row that is gone or a key that decides nothing is a no-op", () => {
    const queue = new HoldQueue();
    const view = renderQueue(queue);
    assert.equal(decideKeypress(queue, view, "y", 7), false);
    assert.equal(decideKeypress(queue, view, "x", 0), false);
    queue.close();
  });

  test("renderHold shows the class, the radius and the rationale", () => {
    const line = renderHold(
      {
        ...call,
        id: "h0009",
        heldAt: 1,
        expiresAt: Date.now() + 60_000,
      },
      8,
      Date.now(),
    );
    assert.ok(line.includes("r1"));
    assert.ok(line.includes("41883"));
    assert.ok(line.includes("human looks first"));
  });

  test("renderHold carries the held arguments so the operator decides on values", () => {
    const line = renderHold(
      {
        ...call,
        id: "h0010",
        heldAt: 1,
        expiresAt: Date.now() + 60_000,
        args: { bucket: "acme-invoices", key: "2026/oct-final.pdf" },
      },
      9,
      Date.now(),
    );
    assert.ok(line.includes("acme-invoices"));
    assert.ok(line.includes("2026/oct-final.pdf"));
  });

  test("renderHold redacts secrets in arguments and never prints the value", () => {
    const line = renderHold(
      {
        ...call,
        id: "h0011",
        heldAt: 1,
        expiresAt: Date.now() + 60_000,
        args: { Authorization: "Bearer sekret-999", note: "call Accounting" },
      },
      10,
      Date.now(),
    );
    assert.ok(line.includes("[redacted]"));
    assert.ok(!line.includes("sekret-999"));
  });

  test("renderHold redacts JSON argument values no key=value pattern would catch", () => {
    const line = renderHold(
      {
        ...call,
        id: "h0013",
        heldAt: 1,
        expiresAt: Date.now() + 60_000,
        args: {
          password: "sekret-42",
          apiKey: "k-999",
          secret_value: "s-777",
          note: "visible",
        },
      },
      12,
      Date.now(),
    );
    assert.ok(!line.includes("sekret-42"));
    assert.ok(!line.includes("k-999"));
    assert.ok(!line.includes("s-777"));
    assert.ok(line.includes("visible"), "non secret arguments stay readable");
  });

  test("renderHold bounds oversized arguments instead of blowing the row", () => {
    const args: Record<string, unknown> = { payload: "x".repeat(500) };
    const line = renderHold(
      {
        ...call,
        id: "h0012",
        heldAt: 1,
        expiresAt: Date.now() + 60_000,
        args,
      },
      11,
      Date.now(),
    );
    assert.ok(line.includes("..."));
    assert.ok(line.length < 400);
  });

  test("renderHold redacts secrets in the shapes serialised JSON hid", () => {
    const line = renderHold(
      {
        ...call,
        id: "h0014",
        heldAt: 1,
        expiresAt: Date.now() + 60_000,
        args: {
          objectKey: "2026/oct-final.pdf",
          passwords: ["sekret-array-1", "sekret-array-2"],
          nested: { passphrase: "sekret-nested" },
          private_key: "sekret-pem",
          connectionString: "postgres://user:sekret-uri@host/db",
          cmd: 'curl -H "Authorization: Bearer sekret-bearer" https://x',
        },
      },
      12,
      Date.now(),
    );
    for (const leaked of [
      "sekret-array-1",
      "sekret-array-2",
      "sekret-nested",
      "sekret-pem",
      "sekret-uri",
      "sekret-bearer",
    ])
      assert.ok(!line.includes(leaked), `${leaked} must not reach the row`);
    assert.ok(
      line.includes("2026/oct-final.pdf"),
      "a non-secret object key stays readable",
    );
  });

  test("renderHold never mutates the held arguments while redacting", () => {
    const args = { credentials: { password: "sekret-99" }, note: "visible" };
    renderHold(
      {
        ...call,
        id: "h0015",
        heldAt: 1,
        expiresAt: Date.now() + 60_000,
        args,
      },
      13,
      Date.now(),
    );
    assert.equal(args.credentials.password, "sekret-99");
  });
});

describe("the approval row hides credentials in every common spelling", () => {
  const row = (value: string) =>
    renderHold({ ...call, id: "h0001", heldAt: 0, expiresAt: 1000, args: { command: value } }, 0, 0);
  for (const [name, value, secret] of [
    ["Basic authorization", "curl -H 'Authorization: Basic dXNlcjpodW50ZXIy' https://api.test", "dXNlcjpodW50ZXIy"],
    ["lowercase bearer", "authorization: bearer abc123secret", "abc123secret"],
    ["Token scheme", "Authorization: Token abc123secret", "abc123secret"],
    ["password without a username", "redis://:hunter2@cache.test:6379", "hunter2"],
    ["token used as the username", "git clone https://ghp_abc123secret@github.com/a/b.git", "ghp_abc123secret"],
  ] as const) {
    test(name, () => {
      assert.ok(!row(value).includes(secret), row(value));
    });
  }
  test("the host and the rest of the command stay readable", () => {
    const shown = row("curl -H 'Authorization: Basic Zm9v' https://api.test/a?mail=x@y.test");
    assert.ok(shown.includes("https://api.test/a?mail=x@y.test"), shown);
  });
});
