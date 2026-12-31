import assert from "node:assert/strict";
import test from "node:test";
import {
  discoverOAuthProtectedResourceMetadata,
  discoverOAuthServerInfo,
  exchangeAuthorization,
  extractWWWAuthenticateParams,
  startAuthorization,
} from "@modelcontextprotocol/sdk/client/auth.js";

import { startLocalMcpHttpServer, type LocalGrantIdentity } from "./http-server.ts";
import {
  OTHER_RESOURCE,
  READ,
  REDIRECT,
  UPSTREAM,
  WRITE,
  assertAbsent,
  form,
  freezeClock,
  opaque,
  rawGet,
  readBody,
  startAuth,
} from "./oauth-conformance-fixture.ts";
import { startMcpFixture } from "./oauth-mcp-conformance-fixture.ts";

type Fixture = Awaited<ReturnType<typeof startMcpFixture>>;

function metadataUrl(f: Fixture): string {
  return new URL("/.well-known/oauth-protected-resource/mcp", f.mcp.url).href;
}

async function expectUnauthorized(f: Fixture, response: Response, label: string): Promise<void> {
  assert.equal(response.status, 401, label);
  const challenge = response.headers.get("www-authenticate") ?? "";
  assert.match(challenge, /^Bearer /, label);
  assert.match(challenge, /error="invalid_token"/, label);
  assert.ok(challenge.includes(`resource_metadata="${metadataUrl(f)}"`), label);
  const body = await readBody(response);
  assert.equal(body.error, "invalid_token", label);
}

async function expectCall(response: Response, expected = "hello"): Promise<string> {
  const text = await response.text();
  assert.equal(response.status, 200, "authorized tool call must return HTTP 200");
  const body = JSON.parse(text) as {
    result?: { isError?: boolean; content?: Array<{ text?: string }> };
    error?: unknown;
  };
  assert.equal(body.error, undefined);
  assert.notEqual(body.result?.isError, true);
  assert.equal(body.result?.content?.[0]?.text, expected);
  return text;
}

test("official MCP SDK discovers the servers from a 401 challenge and completes authorization", async (t) => {
  const f = await startMcpFixture(t);
  const unauthorized = await f.post("tools/list");
  assert.equal(unauthorized.status, 401);
  assert.deepEqual(await readBody(unauthorized), {
    error: "invalid_local_agent_grant",
    reason: "missing-grant",
  });
  assert.equal(
    unauthorized.headers.get("www-authenticate"),
    `Bearer resource_metadata="${metadataUrl(f)}"`,
  );
  const challenge = extractWWWAuthenticateParams(unauthorized);
  assert.equal(challenge.resourceMetadataUrl?.href, metadataUrl(f));
  assert.equal(challenge.error, undefined);
  assert.equal(f.messages.length, 0);

  const discovered = await discoverOAuthServerInfo(f.mcp.url, {
    resourceMetadataUrl: challenge.resourceMetadataUrl!,
  });
  assert.equal(new URL(discovered.authorizationServerUrl).href, f.as.issuer);
  assert.equal(discovered.resourceMetadata?.resource, f.mcp.url.href);
  assert.deepEqual(discovered.resourceMetadata?.authorization_servers, [f.as.issuer]);
  assert.deepEqual(discovered.resourceMetadata?.scopes_supported, [READ, WRITE]);
  const metadata = discovered.authorizationServerMetadata;
  assert.ok(metadata !== undefined);
  assert.equal(metadata.issuer, f.as.issuer);
  assert.deepEqual(metadata.code_challenge_methods_supported, ["S256"]);
  assert.equal(metadata.registration_endpoint, undefined);
  assert.equal("introspection_endpoint" in metadata, false);

  const clientInformation = { client_id: "sdk-conformance-client", token_endpoint_auth_method: "none" };
  const started = await startAuthorization(discovered.authorizationServerUrl, {
    metadata,
    clientInformation,
    redirectUrl: REDIRECT,
    scope: READ,
    state: "sdk-state",
    resource: f.mcp.url,
  });
  assert.equal(started.authorizationUrl.searchParams.get("code_challenge_method"), "S256");
  const authorized = await fetch(started.authorizationUrl, { redirect: "manual" });
  assert.equal(authorized.status, 302);
  await authorized.text();
  const callback = new URL(authorized.headers.get("location") ?? "");
  assert.equal(callback.searchParams.get("iss"), f.as.issuer);
  assert.equal(callback.searchParams.get("state"), "sdk-state");
  const code = callback.searchParams.get("code");
  assert.ok(code !== null);
  const tokens = await exchangeAuthorization(discovered.authorizationServerUrl, {
    metadata,
    clientInformation,
    authorizationCode: code,
    codeVerifier: started.codeVerifier,
    redirectUri: REDIRECT,
    resource: f.mcp.url,
  });
  await expectCall(await f.call(tokens.access_token));
  assert.equal(f.toolCalls().length, 1);
});

test("MCP discovery metadata is consistent, ignores forwarded hosts and omits optional scopes", async (t) => {
  const f = await startMcpFixture(t);
  const forwarded = {
    "x-forwarded-host": "other.example.test",
    "x-forwarded-proto": "https",
  };
  for (const path of [
    "/.well-known/oauth-protected-resource",
    "/.well-known/oauth-protected-resource/mcp",
  ]) {
    const response = await rawGet(new URL(path, f.mcp.url), forwarded);
    assert.equal(response.status, 200);
    assert.equal(response.headers["content-type"], "application/json");
    assert.equal(response.headers["cache-control"], "no-store");
    assert.deepEqual(JSON.parse(response.body), {
      resource: f.mcp.url.href,
      authorization_servers: [f.as.issuer],
      bearer_methods_supported: ["header"],
      scopes_supported: [READ, WRITE],
    });
  }

  const minimal = f.track(await startLocalMcpHttpServer({
    upstreamId: UPSTREAM,
    authorizationServer: f.as.issuer,
    resolveGrant: f.as.resolveGrant,
    validateGrant: f.as.validateGrant,
    proxyOptions: f.proxyOptions,
  }));
  const minimalMetadata = await discoverOAuthProtectedResourceMetadata(minimal.url);
  assert.equal(minimalMetadata.resource, minimal.url.href);
  assert.equal("scopes_supported" in minimalMetadata, false);
  const direct = await fetch(new URL("/.well-known/oauth-protected-resource/mcp", minimal.url));
  assert.deepEqual(await readBody(direct), {
    resource: minimal.url.href,
    authorization_servers: [f.as.issuer],
    bearer_methods_supported: ["header"],
  });

  for (const authorizationServer of [
    "not-a-url",
    "ftp://127.0.0.1/",
    "https://user:password@auth.example.test/",
    "https://auth.example.test/?issuer=other",
    "https://auth.example.test/#issuer",
  ]) {
    await assert.rejects(
      startLocalMcpHttpServer({
        upstreamId: UPSTREAM,
        authorizationServer,
        resolveGrant: f.as.resolveGrant,
        validateGrant: f.as.validateGrant,
        proxyOptions: f.proxyOptions,
      }),
      TypeError,
    );
  }
});

test("MCP rejects OAuth tokens issued for another resource or by another authorization server", async (t) => {
  const f = await startMcpFixture(t);
  const wrongResource = await f.issue({ resource: OTHER_RESOURCE });
  assert.equal(f.as.resolveGrant(wrongResource.token, UPSTREAM)?.resource, OTHER_RESOURCE);

  const foreign = await startAuth(t, {}, f.resource);
  const foreignToken = await foreign.issue();
  const pendingCode = await f.code();

  for (const [label, token] of [
    ["another resource of the same issuer", wrongResource.token],
    ["another issuer", foreignToken.token],
    ["authorization code", pendingCode.code!],
    ["external upstream credential", opaque()],
  ] as const) {
    const response = await f.call(token, READ);
    await expectUnauthorized(f, response, label);
  }
  assert.equal(f.messages.length, 0);

  const local = await f.issue();
  await expectCall(await f.call(local.token));

  // Same resource and issuer, but the authorization server is bound to a
  // different upstream identifier.
  const otherUpstream = f.track(await startLocalMcpHttpServer({
    upstreamId: "another-upstream",
    authorizationServer: f.as.issuer,
    resolveGrant: f.as.resolveGrant,
    validateGrant: f.as.validateGrant,
    proxyOptions: f.proxyOptions,
  }));
  const before = f.messages.length;
  const refused = await fetch(otherUpstream.url, {
    method: "POST",
    headers: {
      authorization: `Bearer ${local.token}`,
      "content-type": "application/json",
      accept: "application/json, text/event-stream",
    },
    body: "{}",
  });
  assert.equal(refused.status, 401);
  assert.match(refused.headers.get("www-authenticate") ?? "", /error="invalid_token"/);
  await refused.text();
  assert.equal(f.messages.length, before);
});

test("MCP enforces all required OAuth scopes and limits tool visibility to consent", async (t) => {
  const f = await startMcpFixture(t, {
    requiredScopes: [READ, WRITE],
    auth: {
      decision: (request) => ({
        approved: true,
        identity: {
          agentId: "conformance-agent",
          toolScope: request.clientId === "narrowed-client" ? [READ] : [...request.scopes],
        },
      }),
    },
  });
  for (const overrides of [
    { scope: READ },
    { scope: WRITE },
    { scope: `${READ} ${WRITE}`, client_id: "narrowed-client" },
  ] as Record<string, string>[]) {
    const issued = await f.issue(overrides);
    const response = await f.call(issued.token);
    assert.equal(response.status, 403);
    const challenge = response.headers.get("www-authenticate") ?? "";
    assert.match(challenge, /^Bearer /);
    assert.match(challenge, /error="insufficient_scope"/);
    assert.ok(challenge.includes(`scope="${READ} ${WRITE}"`));
    assert.ok(challenge.includes(`resource_metadata="${metadataUrl(f)}"`));
    const text = await response.text();
    assert.equal((JSON.parse(text) as { error: string }).error, "insufficient_scope");
    assertAbsent(text + challenge, issued.token, "insufficient-scope response");
  }
  assert.equal(f.messages.length, 0);

  const full = await f.issue({ scope: `${WRITE} ${READ}` });
  const list = await f.post("tools/list", full.token);
  assert.equal(list.status, 200);
  const listed = await readBody(list);
  assert.deepEqual(
    (listed.result.tools as Array<{ name: string }>).map((tool) => tool.name).sort(),
    [READ, WRITE].sort(),
  );
  await expectCall(await f.call(full.token, WRITE));
});

test("MCP hides and refuses tools outside the scopes approved during consent", async (t) => {
  const f = await startMcpFixture(t, {
    auth: {
      decision: () => ({
        approved: true,
        identity: { agentId: "conformance-agent", toolScope: [READ] },
      }),
    },
  });
  const issued = await f.issue();
  const list = await f.post("tools/list", issued.token);
  assert.equal(list.status, 200);
  const listed = await readBody(list);
  assert.deepEqual(
    (listed.result.tools as Array<{ name: string }>).map((tool) => tool.name),
    [READ],
  );
  const denied = await f.call(issued.token, WRITE);
  const body = await readBody(denied);
  assert.ok(denied.status !== 200 || body.error !== undefined || body.result?.isError === true);
  assert.equal(f.toolCalls().length, 0);
  await expectCall(await f.call(issued.token, READ));
  assert.equal(f.toolCalls().length, 1);
});

test("MCP accepts bearer credentials only from the Authorization header", async (t) => {
  const f = await startMcpFixture(t);
  const { token } = await f.issue();

  for (const query of [
    new URLSearchParams({ access_token: token }).toString(),
    new URLSearchParams({ token }).toString(),
  ]) {
    const response = await f.post("tools/list", undefined, { query });
    assert.equal(response.status, 401);
    assert.equal(
      response.headers.get("www-authenticate"),
      `Bearer resource_metadata="${metadataUrl(f)}"`,
    );
    assertAbsent(await response.text(), token, "query authentication response");
  }

  const cookie = await f.post("tools/list", undefined, {
    headers: { cookie: `access_token=${token}` },
  });
  assert.equal(cookie.status, 401);
  await cookie.text();

  for (const authorization of [
    `Basic ${token}`,
    `DPoP ${token}`,
    "Bearer",
    "Bearer ",
    `Bearer a, Bearer ${token}`,
  ]) {
    const response = await f.post("tools/list", undefined, { headers: { authorization } });
    assert.ok(response.status === 400 || response.status === 401, "invalid authorization header must fail");
    const challenge = response.headers.get("www-authenticate") ?? "";
    assert.match(challenge, /^Bearer/);
    const text = await response.text();
    assertAbsent(text + challenge, token, "invalid authorization response");
  }
  assert.equal(f.messages.length, 0);

  const lowercase = await f.post("tools/list", undefined, {
    headers: { authorization: `bearer ${token}` },
  });
  assert.equal(lowercase.status, 200, "Bearer authentication scheme is case-insensitive");
  await lowercase.text();
});

test("MCP refuses revoked and expired OAuth tokens on tool calls", async (t) => {
  const clock = freezeClock(t);
  const f = await startMcpFixture(t, { auth: { accessTokenTtlSeconds: 10 } });
  const revoked = await f.issue();
  const expiring = await f.issue();
  await expectCall(await f.call(revoked.token));
  await expectCall(await f.call(expiring.token));

  const revocation = await form(f.as, "revoke", { token: revoked.token });
  assert.equal(revocation.status, 200);
  await revocation.text();
  const before = f.messages.length;
  await expectUnauthorized(f, await f.call(revoked.token), "revoked token");
  assert.equal(f.messages.length, before);

  clock.set(clock.now() + 9_999);
  await expectCall(await f.call(expiring.token));
  const beforeExpiry = f.messages.length;
  clock.set(clock.now() + 1);
  await expectUnauthorized(f, await f.call(expiring.token), "expired token");
  assert.equal(f.messages.length, beforeExpiry);

  const fresh = await f.issue();
  await expectCall(await f.call(fresh.token));
  await f.as.close();
  const beforeClose = f.messages.length;
  await expectUnauthorized(f, await f.call(fresh.token), "closed authorization server");
  assert.equal(f.messages.length, beforeClose);
});

for (const action of ["revoke", "expire"] as const) {
  test(`MCP stops an in-flight tool call when the OAuth token undergoes ${action}`, async (t) => {
    const clock = freezeClock(t);
    const f = await startMcpFixture(t, { auth: { accessTokenTtlSeconds: 10 } });
    const { token } = await f.issue();
    let triggered = 0;
    f.onList(async () => {
      triggered += 1;
      if (action === "revoke") {
        const response = await form(f.as, "revoke", { token });
        await response.text();
        assert.equal(response.status, 200);
      } else {
        clock.set(clock.now() + 10_000);
      }
    });
    const response = await f.call(token);
    const text = await response.text();
    assert.ok(triggered > 0, "the grant must change while the request is in flight");
    assert.equal(f.toolCalls().length, 0);
    assertAbsent(text, token, "in-flight failure response");
  });
}

test("MCP fails closed for malformed, expired or unavailable grant results", async (t) => {
  const f = await startMcpFixture(t);
  const token = opaque();
  let current: LocalGrantIdentity | null = null;
  let fail = false;
  const server = f.track(await startLocalMcpHttpServer({
    upstreamId: UPSTREAM,
    authorizationServer: f.as.issuer,
    proxyOptions: f.proxyOptions,
    resolveGrant() {
      if (fail) throw new Error("grant store unavailable");
      return current;
    },
    validateGrant() { return current; },
  }));

  const base: LocalGrantIdentity = {
    agentId: "conformance-agent",
    toolScope: [READ],
    expiresAt: Date.now() + 60_000,
    resource: server.url.href,
  };
  const cases: Array<[string, LocalGrantIdentity | null]> = [
    ["missing", null],
    ["invalid resource URL", { ...base, resource: "not-a-url" }],
    ["different path", { ...base, resource: new URL("/other", server.url).href }],
    ["expired", { ...base, expiresAt: Date.now() - 1 }],
    ["non-finite expiry", { ...base, expiresAt: Number.NaN }],
    ["empty scope", { ...base, toolScope: [] }],
    ["missing agent", { ...base, agentId: "" }],
  ];
  async function send(): Promise<Response> {
    return fetch(server.url, {
      method: "POST",
      headers: {
        authorization: `Bearer ${token}`,
        accept: "application/json, text/event-stream",
        "content-type": "application/json",
        "mcp-protocol-version": "2026-07-28",
        "mcp-method": "tools/list",
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method: "tools/list",
        params: {
          _meta: {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": { name: "nomo-conformance", version: "1" },
          },
        },
      }),
    });
  }
  for (const [label, grant] of cases) {
    current = grant;
    const response = await send();
    assert.equal(response.status, 401, label);
    assert.match(response.headers.get("www-authenticate") ?? "", /error="invalid_token"/, label);
    await response.text();
  }
  fail = true;
  const unavailable = await send();
  assert.equal(unavailable.status, 401);
  assert.equal((await unavailable.text()).includes("grant store unavailable"), false);
  assert.equal(f.messages.length, 0);

  // Local grants from before OAuth resource binding omit the resource. They
  // remain bound to the server that resolves them.
  fail = false;
  const { resource: _resource, ...legacy } = base;
  current = legacy;
  const compatible = await send();
  assert.equal(compatible.status, 200);
  await compatible.text();
});

test("MCP rejects a bearer header with trailing extra credentials data", {
  skip: "Known discrepancy: the MCP SDK ignores text after the bearer token in the Authorization header.",
}, async (t) => {
  const f = await startMcpFixture(t);
  const { token } = await f.issue();
  const response = await f.post("tools/list", undefined, {
    headers: { authorization: `Bearer ${token} extra` },
  });
  await response.text();
  assert.ok(response.status === 400 || response.status === 401);
  assert.equal(f.messages.length, 0);
});
