/**
 * Hosted approval decisions over real HTTP and real SQL rows: a denial needs a
 * reason, the reason and the verified actor are stored, and a late, repeated or
 * unknown decision answers with the status the dashboard expects.
 * Runs only in the disposable database used by the cloud gate.
 */
import test from "node:test";
import assert from "node:assert/strict";
import { randomBytes, randomUUID } from "node:crypto";
import { validateCloudTestEnvironment } from "../scripts/src/cloud-test-config.mjs";
import { sealSession } from "./account.mjs";
import { database, read, write } from "./store.mjs";
import { OPERATOR_OWNER } from "./owner.mjs";

if (process.env.NOMO_GUI_DATABASE_TEST === "1")
  validateCloudTestEnvironment(process.env);

test(
  "hosted approval decisions require a denial reason, report conflicts and record the verified actor",
  {
    skip: process.env.NOMO_GUI_DATABASE_TEST !== "1",
  },
  async (t) => {
    const account = randomUUID();
    const sealKey = randomBytes(32).toString("hex");
    process.env.SUPABASE_URL = "https://provider.invalid";
    process.env.SUPABASE_ANON_KEY = "disposable-test-key";
    process.env.NOMO_ACCOUNT_SEAL_KEY = sealKey;
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (input, init) => {
      if (String(input) === "https://provider.invalid/auth/v1/user") {
        const token = init?.headers?.Authorization?.replace(/^Bearer /, "");
        return Promise.resolve(
          Response.json(token === `account:${account}` ? { id: account } : {}, {
            status: token === `account:${account}` ? 200 : 401,
          }),
        );
      }
      return originalFetch(input, init);
    };
    const { default: app } = await import("./server.mjs");
    const server = app.listen(0, "127.0.0.1");
    await new Promise((resolve) => server.once("listening", resolve));
    t.after(async () => {
      server.closeAllConnections();
      await new Promise((resolve) => server.close(resolve));
      globalThis.fetch = originalFetch;
      await database().end();
    });
    const base = `http://127.0.0.1:${server.address().port}`;
    const accountCookie = `__Host-void-account=${sealSession(
      {
        userId: account,
        accessToken: `account:${account}`,
        refreshToken: `refresh:${account}`,
        accessTokenExpiresAt: Date.now() + 60 * 60 * 1000,
        expiresAt: Date.now() + 60000,
      },
      sealKey,
    )}`;
    const request = async (owner, path, body) => {
      const response = await originalFetch(base + path, {
        method: "POST",
        headers: {
          ...(owner === OPERATOR_OWNER
            ? { authorization: `Bearer ${process.env.NOMO_CONTROL_TOKEN}` }
            : { cookie: accountCookie }),
          "content-type": "application/json",
        },
        body: JSON.stringify(body),
      });
      return { status: response.status, body: await response.json() };
    };
    const decide = (owner, holdId, body) =>
      request(
        owner,
        `/api/approvals/${encodeURIComponent(holdId)}/decision`,
        body,
      );

    const suffix = randomUUID();
    const seed = async (owner, name, hold = {}) => {
      const sessionId = `s-${name}-${suffix}`;
      const holdId = `${sessionId}-1-0-0`;
      await write(owner, `session:${sessionId}`, {
        id: sessionId,
        workspace: `w-${suffix}`,
        title: name,
        createdAt: new Date().toISOString(),
        status: "running",
        generation: 1,
        events: [],
        messages: [],
        tools: [],
      });
      const record = {
        holdId,
        sessionId,
        call: { tool: "void_workspace_write", klass: "r2" },
        expiresAt: Date.now() + 60_000,
        decisionToken: randomBytes(24).toString("base64url"),
        status: "pending",
        notify: [],
        ...hold,
      };
      await write(owner, `hold:${holdId}`, record);
      return record;
    };

    // A denial without a usable reason is refused and writes nothing.
    const deny = await seed(OPERATOR_OWNER, "deny");
    for (const reason of [undefined, "", "   "]) {
      const refused = await decide(OPERATOR_OWNER, deny.holdId, {
        kind: "denied",
        token: deny.decisionToken,
        ...(reason === undefined ? {} : { reason }),
      });
      assert.equal(
        refused.status,
        400,
        `denial reason ${JSON.stringify(reason)}`,
      );
      assert.equal(refused.body.error, "denial_reason_required");
      assert.equal(typeof refused.body.message, "string");
    }
    const invalid = await decide(OPERATOR_OWNER, deny.holdId, {
      kind: "denied",
      token: deny.decisionToken,
      reason: "bad\u0007reason",
    });
    assert.equal(invalid.status, 400);
    assert.equal(invalid.body.error, "invalid_reason");
    assert.equal(
      (await read(OPERATOR_OWNER, `hold:${deny.holdId}`)).status,
      "pending",
    );

    // A denial with a reason is stored with that reason and the operator actor,
    // and a caller-supplied label is not trusted.
    const denied = await decide(OPERATOR_OWNER, deny.holdId, {
      kind: "denied",
      token: deny.decisionToken,
      by: "control-plane",
      reason: "  wrong target file  ",
    });
    assert.equal(denied.status, 200);
    const storedDenial = await read(OPERATOR_OWNER, `hold:${deny.holdId}`);
    assert.equal(storedDenial.status, "denied");
    assert.equal(storedDenial.reason, "wrong target file");
    assert.equal(storedDenial.by, "operator");

    // A second decision on the resolved hold is a conflict, not a generic 400.
    const again = await decide(OPERATOR_OWNER, deny.holdId, {
      kind: "approved",
      token: deny.decisionToken,
    });
    assert.equal(again.status, 409);
    assert.equal(again.body.error, "approval_conflict");
    assert.equal(
      (await read(OPERATOR_OWNER, `hold:${deny.holdId}`)).status,
      "denied",
    );

    // An expired hold is a conflict too.
    const expired = await seed(OPERATOR_OWNER, "expired", {
      expiresAt: Date.now() - 1,
    });
    const late = await decide(OPERATOR_OWNER, expired.holdId, {
      kind: "approved",
      token: expired.decisionToken,
    });
    assert.equal(late.status, 409);
    assert.equal(
      (await read(OPERATOR_OWNER, `hold:${expired.holdId}`)).status,
      "pending",
    );

    // A hold whose session is no longer running cannot be decided.
    const stopped = await seed(OPERATOR_OWNER, "stopped");
    const stoppedSession = await read(
      OPERATOR_OWNER,
      `session:${stopped.sessionId}`,
    );
    await write(OPERATOR_OWNER, `session:${stopped.sessionId}`, {
      ...stoppedSession,
      status: "cancelled",
    });
    assert.equal(
      (
        await decide(OPERATOR_OWNER, stopped.holdId, {
          kind: "approved",
          token: stopped.decisionToken,
        })
      ).status,
      409,
    );

    // Unknown ids are 404; a wrong token is still 403.
    const unknown = await decide(OPERATOR_OWNER, `missing-${suffix}`, {
      kind: "approved",
      token: "x",
    });
    assert.equal(unknown.status, 404);
    assert.equal(unknown.body.error, "hold_not_found");
    const approve = await seed(OPERATOR_OWNER, "approve");
    assert.equal(
      (
        await decide(OPERATOR_OWNER, approve.holdId, {
          kind: "approved",
          token: "wrong",
        })
      ).status,
      403,
    );
    assert.equal(
      (
        await decide(OPERATOR_OWNER, approve.holdId, {
          kind: "maybe",
          token: approve.decisionToken,
        })
      ).status,
      400,
    );

    // An approval needs no reason and records the operator.
    const approved = await decide(OPERATOR_OWNER, approve.holdId, {
      kind: "approved",
      token: approve.decisionToken,
    });
    assert.equal(approved.status, 200);
    const storedApproval = await read(OPERATOR_OWNER, `hold:${approve.holdId}`);
    assert.equal(storedApproval.status, "approved");
    assert.equal(storedApproval.by, "operator");
    assert.equal("reason" in storedApproval, false);

    // A signed-in account is recorded as that account, distinct from the operator.
    const own = await seed(account, "account");
    const byAccount = await decide(account, own.holdId, {
      kind: "denied",
      token: own.decisionToken,
      reason: "not this account's plan",
    });
    assert.equal(byAccount.status, 200);
    const storedAccount = await read(account, `hold:${own.holdId}`);
    assert.equal(storedAccount.by, `account:${account}`);
    assert.equal(storedAccount.reason, "not this account's plan");
    // Another owner's hold is unknown to this account.
    assert.equal(
      (
        await decide(account, approve.holdId, {
          kind: "approved",
          token: approve.decisionToken,
        })
      ).status,
      404,
    );
  },
);
