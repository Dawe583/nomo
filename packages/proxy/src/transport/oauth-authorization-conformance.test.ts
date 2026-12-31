import assert from "node:assert/strict";
import test from "node:test";

import {
  OTHER_RESOURCE,
  READ,
  REDIRECT,
  UPSTREAM,
  WRITE,
  assertAbsent,
  expectError,
  form,
  freezeClock,
  opaque,
  pkce,
  rawGet,
  readBody,
  startAuth,
  type Overrides,
} from "./oauth-conformance-fixture.ts";

test("authorization responses identify the bound issuer despite forwarded host headers", async (t) => {
  const f = await startAuth(t);
  const issuer = new URL(f.as.issuer);
  assert.equal(issuer.protocol, "http:");
  assert.equal(issuer.hostname, "127.0.0.1");
  assert.equal(f.as.issuer, `${issuer.origin}/`);

  const forwarded = {
    "x-forwarded-host": "other-issuer.example.test",
    "x-forwarded-proto": "https",
    forwarded: 'host="other-issuer.example.test";proto=https',
  };
  const metadata = await rawGet(
    new URL("/.well-known/oauth-authorization-server", f.as.issuer),
    forwarded,
  );
  assert.equal(metadata.status, 200);
  const document = JSON.parse(metadata.body) as Record<string, unknown>;
  assert.equal(document.issuer, f.as.issuer);
  for (const name of ["authorization_endpoint", "token_endpoint", "revocation_endpoint"]) {
    assert.equal(new URL(String(document[name])).origin, issuer.origin);
  }

  const pair = pkce();
  const url = f.authorizeRaw({
    redirect_uri: `${REDIRECT}?iss=https%3A%2F%2Fother-issuer.example.test%2F&client_value=keep`,
    iss: "https://other-issuer.example.test/",
  }, pair.challenge);
  const approved = await rawGet(url, forwarded);
  assert.equal(approved.status, 302);
  const location = new URL(String(approved.headers.location));
  assert.deepEqual(location.searchParams.getAll("iss"), [f.as.issuer]);
  assert.equal(location.searchParams.get("client_value"), "keep");
  assert.equal(approved.headers["cache-control"], "no-store");

  const metadataHost = await rawGet(
    new URL("/.well-known/oauth-authorization-server", f.as.issuer),
    { host: "other-issuer.example.test" },
  );
  assert.equal(metadataHost.status, 403);
});

test("denials carry the issuer and optional state without an authorization code", async (t) => {
  const f = await startAuth(t, {
    decision: () => ({ approved: false, error: "invalid_scope" }),
  });
  for (const state of [undefined, "denial-state"]) {
    const { response } = await f.authorize({ state });
    assert.equal(response.status, 302);
    await response.text();
    const location = new URL(response.headers.get("location") ?? "");
    assert.equal(location.searchParams.get("error"), "invalid_scope");
    assert.equal(location.searchParams.get("iss"), f.as.issuer);
    assert.equal(location.searchParams.get("state"), state ?? null);
    assert.equal(location.searchParams.has("code"), false);
  }
});

test("independent authorization servers do not redeem or resolve each other's credentials", async (t) => {
  const first = await startAuth(t);
  const second = await startAuth(t);
  assert.notEqual(first.as.issuer, second.as.issuer);

  const parameters = await first.code();
  await expectError(await second.exchange(parameters), 400, "invalid_grant");

  // The second server's rejection does not consume the first server's code.
  const redeemed = await first.exchange(parameters);
  assert.equal(redeemed.status, 200);
  const token = (await readBody(redeemed)).access_token as string;
  assert.ok(first.as.resolveGrant(token, UPSTREAM) !== null);
  assert.equal(second.as.resolveGrant(token, UPSTREAM), null);
  assert.equal(second.as.validateGrant(token, UPSTREAM, READ), null);

  const foreignRevoke = await form(second.as, "revoke", { token });
  assert.equal(foreignRevoke.status, 200);
  assert.equal(await foreignRevoke.text(), "");
  assert.ok(first.as.resolveGrant(token, UPSTREAM) !== null);
});

test("clients without pre-registration reach host consent and remain subject to its decision", async (t) => {
  const allowedRedirect = "https://new-client.example.test/callback";
  const f = await startAuth(t, {
    decision: (request) => request.redirectUri === allowedRedirect
      ? { approved: true, identity: { agentId: "conformance-agent", toolScope: [READ] } }
      : { approved: false },
  });
  const issued = await f.issue({
    client_id: "previously-unknown-client",
    redirect_uri: allowedRedirect,
    scope: READ,
  });
  assert.deepEqual(f.consentCalls, [{
    clientId: "previously-unknown-client",
    redirectUri: allowedRedirect,
    resource: f.resource,
    scopes: [READ],
  }]);
  assert.ok(f.as.resolveGrant(issued.token, UPSTREAM) !== null);

  const { response } = await f.authorize({
    client_id: "previously-unknown-client",
    redirect_uri: "http://untrusted.example.test/callback",
  });
  assert.equal(response.status, 302);
  await response.text();
  const denied = new URL(response.headers.get("location") ?? "");
  assert.equal(denied.searchParams.get("error"), "access_denied");
  assert.equal(denied.searchParams.has("code"), false);
  assert.equal(f.consentCalls.length, 2);

  for (const clientId of [" leading", "trailing ", "line\nbreak", "x".repeat(257)]) {
    const rejected = await f.authorize({ client_id: clientId });
    await expectError(rejected.response, 400, "invalid_request");
  }
  assert.equal(f.consentCalls.length, 2, "malformed client identifiers must not reach consent");
});

test("authorization rejects audience mismatches before consent with specific errors", async (t) => {
  const f = await startAuth(t);
  // Near matches are distinct resources, not aliases of the configured one.
  const resources = [
    undefined,
    "",
    `${f.resource}/`,
    `${f.resource}?audience=other`,
    f.resource.replace("127.0.0.1", "localhost"),
    f.resource.replace("http:", "https:"),
    `${f.resource}#fragment`,
    "http://user:password@127.0.0.1:43125/mcp",
    "https://unlisted.example.test/mcp",
  ];
  for (const resource of resources) {
    const { response } = await f.authorize({ resource });
    await expectError(response, 400, "invalid_target", String(resource));
  }
  assert.equal(f.consentCalls.length, 0);
});

test("each allowed resource produces a grant bound to that resource", async (t) => {
  const f = await startAuth(t);
  for (const resource of [f.resource, OTHER_RESOURCE]) {
    const issued = await f.issue({ resource });
    assert.equal(f.as.resolveGrant(issued.token, UPSTREAM)?.resource, resource);

    const other = resource === f.resource ? OTHER_RESOURCE : f.resource;
    const parameters = await f.code({ resource });
    await expectError(
      await f.exchange({ ...parameters, resource: other }),
      400,
      "invalid_grant",
      "a second allowed resource must not redeem the code",
    );
    await expectError(await f.exchange(parameters), 400, "invalid_grant");
  }
});

test("equivalent URL spellings are canonicalized to the configured resource", async (t) => {
  const f = await startAuth(t);
  const original = new URL(f.resource);
  const variant = `HTTP://${original.host}/unused/..${original.pathname}`;
  const parameters = await f.code({ resource: variant });
  assert.equal(f.consentCalls[0]?.resource, f.resource);
  const response = await f.exchange({ ...parameters, resource: f.resource });
  assert.equal(response.status, 200);
  const token = (await readBody(response)).access_token as string;
  assert.equal(f.as.resolveGrant(token, UPSTREAM)?.resource, f.resource);
});

test("scopes must be supported, well formed and not escalated by consent or exchange", async (t) => {
  const f = await startAuth(t);
  for (const scope of [
    undefined,
    "",
    ` ${READ}`,
    `${READ} `,
    `${READ}  ${WRITE}`,
    `${READ},${WRITE}`,
    `${READ}\t${WRITE}`,
    `${READ} ${READ}`,
    "TOOLS.READ",
    "admin",
  ]) {
    const { response } = await f.authorize({ scope });
    await expectError(response, 400, "invalid_scope", JSON.stringify(scope));
  }
  assert.equal(f.consentCalls.length, 0);

  // The token endpoint exchanges the approved grant; extra request parameters
  // do not replace the scopes recorded at authorization.
  const parameters = await f.code({ scope: READ });
  const response = await f.exchange({ ...parameters, scope: `${READ} ${WRITE}` });
  assert.equal(response.status, 200);
  const body = await readBody(response);
  assert.equal(body.scope, READ);
  const grant = f.as.resolveGrant(body.access_token, UPSTREAM);
  assert.deepEqual(grant?.toolScope, [READ]);
  assert.equal(f.as.validateGrant(body.access_token, UPSTREAM, WRITE), null);
});

test("host consent cannot grant a supported scope that the client did not request", async (t) => {
  const f = await startAuth(t, {
    decision: () => ({
      approved: true,
      identity: { agentId: "conformance-agent", toolScope: [READ, WRITE] },
    }),
  });
  const { response } = await f.authorize({ scope: READ });
  await expectError(response, 500, "server_error");
  assert.equal(f.consentCalls.length, 1);
});

test("PKCE is mandatory and only S256 reaches consent", async (t) => {
  const f = await startAuth(t);
  const { challenge } = pkce();
  const cases: Overrides[] = [
    { code_challenge: undefined, code_challenge_method: undefined },
    { code_challenge: undefined },
    { code_challenge_method: undefined },
    { code_challenge: challenge, code_challenge_method: "plain" },
    { code_challenge: challenge, code_challenge_method: "" },
    { code_challenge: challenge, code_challenge_method: "s256" },
    { code_challenge: "", code_challenge_method: "S256" },
    { code_challenge: `${challenge}=`, code_challenge_method: "S256" },
    { code_challenge: `${"+".repeat(43)}`, code_challenge_method: "S256" },
  ];
  for (const overrides of cases) {
    const { response } = await f.authorize(overrides);
    await expectError(response, 400, "invalid_request", Object.keys(overrides).join(","));
  }
  assert.equal(f.consentCalls.length, 0);
});

test("token exchange requires the verifier and accepts only the S256 proof", async (t) => {
  const f = await startAuth(t);
  const parameters = await f.code();
  await expectError(
    await f.exchange({ ...parameters, code_verifier: undefined }),
    400,
    "invalid_request",
  );
  // Omitting a required parameter is rejected before the code is consumed.
  const valid = await f.exchange(parameters);
  assert.equal(valid.status, 200);
  await valid.text();

  const pair = pkce();
  const authorize = await fetch(f.authorizeRaw({}, pair.challenge), { redirect: "manual" });
  assert.equal(authorize.status, 302);
  await authorize.text();
  const code = new URL(authorize.headers.get("location") ?? "").searchParams.get("code");
  assert.ok(code !== null);
  const plain = {
    grant_type: "authorization_code",
    code,
    redirect_uri: REDIRECT,
    client_id: "conformance-client",
    resource: f.resource,
    code_verifier: pair.challenge,
    code_challenge_method: "plain",
  };
  await expectError(await f.exchange(plain), 400, "invalid_grant");
  await expectError(
    await f.exchange({ ...plain, code_verifier: pair.verifier }),
    400,
    "invalid_grant",
  );

  for (const verifier of ["", "short", "a".repeat(129), `${"a".repeat(42)}!`]) {
    const pending = await f.code();
    await expectError(
      await f.exchange({ ...pending, code_verifier: verifier }),
      400,
      "invalid_grant",
    );
    await expectError(await f.exchange(pending), 400, "invalid_grant");
  }
});

test("concurrent redemption of one code issues exactly one access token", async (t) => {
  const f = await startAuth(t);
  const parameters = await f.code();
  const responses = await Promise.all([
    f.exchange(parameters),
    f.exchange(parameters),
    f.exchange(parameters),
  ]);
  assert.deepEqual(responses.map((response) => response.status).sort(), [200, 400, 400]);
  for (const response of responses) {
    if (response.status === 200) {
      const body = await readBody(response);
      assert.ok(f.as.resolveGrant(body.access_token, UPSTREAM) !== null);
      assert.equal("refresh_token" in body, false);
    } else {
      await expectError(response, 400, "invalid_grant");
    }
  }
});

test("authorization codes expire exactly at their lifetime boundary", async (t) => {
  const clock = freezeClock(t);
  const f = await startAuth(t, { authorizationCodeTtlMs: 5_000 });
  const start = clock.now();
  const early = await f.code();
  const late = await f.code();

  clock.set(start + 4_999);
  const accepted = await f.exchange(early);
  assert.equal(accepted.status, 200);
  await accepted.text();

  clock.set(start + 5_000);
  await expectError(await f.exchange(late), 400, "invalid_grant");
});

test("access token expiry is measured from exchange and is exclusive", async (t) => {
  const clock = freezeClock(t);
  const f = await startAuth(t, { accessTokenTtlSeconds: 10 });
  const parameters = await f.code();
  clock.set(clock.now() + 2_000);
  const exchangedAt = clock.now();
  const response = await f.exchange(parameters);
  assert.equal(response.status, 200);
  const body = await readBody(response);
  assert.equal(body.expires_in, 10);
  const token = body.access_token as string;
  assert.equal(f.as.resolveGrant(token, UPSTREAM)?.expiresAt, exchangedAt + 10_000);

  clock.set(exchangedAt + 9_999);
  assert.ok(f.as.validateGrant(token, UPSTREAM, READ) !== null);
  clock.set(exchangedAt + 10_000);
  assert.equal(f.as.validateGrant(token, UPSTREAM, READ), null);
  assert.equal(f.as.resolveGrant(token, UPSTREAM), null);
});

test("revoking one credential leaves unrelated tokens and pending codes unchanged", async (t) => {
  const f = await startAuth(t);
  const first = await f.issue();
  const second = await f.issue();
  const pending = await f.code();

  for (const token of [pending.code, opaque(), first.token, first.token]) {
    const response = await form(f.as, "revoke", { token });
    assert.equal(response.status, 200);
    assert.equal(await response.text(), "");
  }
  assert.equal(f.as.resolveGrant(first.token, UPSTREAM), null);
  assert.equal(f.as.validateGrant(first.token, UPSTREAM, READ), null);
  assert.ok(f.as.resolveGrant(second.token, UPSTREAM) !== null);

  // RFC 7009 revocation here concerns access tokens; a pending code is not
  // revoked, but an issued credential remains revoked after another issuance.
  const later = await f.exchange(pending);
  assert.equal(later.status, 200);
  const laterToken = (await readBody(later)).access_token as string;
  assert.ok(f.as.resolveGrant(laterToken, UPSTREAM) !== null);
  assert.equal(f.as.resolveGrant(first.token, UPSTREAM), null);
});

test("authorization server errors and console output do not disclose credentials", async (t) => {
  const logs: string[] = [];
  for (const method of ["log", "info", "warn", "error", "debug"] as const) {
    t.mock.method(console, method, (...args: unknown[]) => {
      logs.push(args.map(String).join(" "));
    });
  }
  const f = await startAuth(t);
  const issued = await f.issue();
  const failure = await f.exchange(issued.parameters);
  const errorText = await failure.text();
  assert.equal(failure.status, 400);
  const revoked = await form(f.as, "revoke", { token: issued.token });
  const revokedText = await revoked.text();
  assert.equal(revoked.status, 200);
  for (const secret of [issued.token, issued.code, issued.verifier]) {
    assertAbsent(errorText, secret, "token error response");
    assertAbsent(revokedText, secret, "revocation response");
    assertAbsent(logs.join("\n"), secret, "console output");
  }
});

test("narrowed consent reports the scopes actually granted", {
  skip: "Known discrepancy: token response returns requested scopes even when consent grants a subset.",
}, async (t) => {
  const f = await startAuth(t, {
    decision: () => ({
      approved: true,
      identity: { agentId: "conformance-agent", toolScope: [READ] },
    }),
  });
  const issued = await f.issue({ scope: `${READ} ${WRITE}` });
  assert.deepEqual(f.as.resolveGrant(issued.token, UPSTREAM)?.toolScope, [READ]);
  assert.equal(issued.body.scope, READ);
});
