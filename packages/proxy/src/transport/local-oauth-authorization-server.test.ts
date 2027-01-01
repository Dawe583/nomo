import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomBytes } from "node:crypto";
import { createServer as createNetServer } from "node:net";
import test from "node:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { keyProviderFromPkcs8 } from "../../../ledger/src/sign.ts";
import type { UpstreamEvents } from "../bin.ts";
import type { UpstreamProcess } from "./stdio.ts";
import { startLocalMcpHttpServer } from "./http-server.ts";
import {
  startLocalOAuthAuthorizationServer,
  type LocalOAuthAuthorizationServer,
  type LocalOAuthConsentDecision,
  type LocalOAuthConsentRequest,
} from "./local-oauth-authorization-server.ts";

const currentMeta = {
  "io.modelcontextprotocol/protocolVersion": "2026-07-28",
  "io.modelcontextprotocol/clientCapabilities": {},
  "io.modelcontextprotocol/clientInfo": { name: "nomo-test", version: "1" },
};

const REDIRECT_URI = "https://client.example.test/callback";
const DENIED_REDIRECT_URI = "https://untrusted.example.test/callback";

type Fixture = {
  as: LocalOAuthAuthorizationServer;
  port: number;
  resource: string;
  server: Awaited<ReturnType<typeof startLocalMcpHttpServer>>;
  targetMessages: Array<Record<string, unknown>>;
  consentCalls: LocalOAuthConsentRequest[];
  close: () => Promise<void>;
};

async function reserveLoopbackPort(): Promise<number> {
  const probe = createNetServer();
  await new Promise<void>((resolve, reject) => {
    probe.once("error", reject);
    probe.listen(0, "127.0.0.1", () => resolve());
  });
  const address = probe.address();
  if (address === null || typeof address === "string")
    throw new Error("probe listener has no TCP address");
  const port = address.port;
  await new Promise<void>((resolve, reject) => {
    probe.close((error) => error ? reject(error) : resolve());
  });
  return port;
}

function pkcePair(): { verifier: string; challenge: string } {
  const verifier = randomBytes(32).toString("base64url");
  const challenge = createHash("sha256").update(verifier).digest("base64url");
  return { verifier, challenge };
}

/**
 * Starts the loopback authorization server and the local MCP endpoint that
 * trusts it. The MCP port is reserved first so the authorization server can be
 * configured with the exact resource identifier before either listener exists.
 */
async function startFixture(options: {
  authorizationCodeTtlMs?: number;
  accessTokenTtlSeconds?: number;
} = {}): Promise<Fixture> {
  const directory = await mkdtemp(join(tmpdir(), "nomo-local-oauth-"));
  const policyPath = join(directory, "policy.yml");
  await writeFile(
    policyPath,
    "version: 1\nrules:\n  - match: {}\n    decision: allow\n",
  );
  const port = await reserveLoopbackPort();
  const resource = `http://127.0.0.1:${port}/mcp`;
  const targetMessages: Array<Record<string, unknown>> = [];
  const consentCalls: LocalOAuthConsentRequest[] = [];
  const as = await startLocalOAuthAuthorizationServer({
    port: 0,
    scopesSupported: ["aws.s3.bucket.delete", "mcp:tools"],
    allowedResources: [resource],
    upstreamId: "fixture-upstream",
    ...(options.authorizationCodeTtlMs === undefined
      ? {}
      : { authorizationCodeTtlMs: options.authorizationCodeTtlMs }),
    ...(options.accessTokenTtlSeconds === undefined
      ? {}
      : { accessTokenTtlSeconds: options.accessTokenTtlSeconds }),
    consent(request) {
      consentCalls.push(request);
      if (request.clientId === "denied-client")
        return { approved: false, errorDescription: "user declined" };
      if (request.clientId === "throwing-client") throw new Error("consent unavailable");
      if (request.clientId === "greedy-client")
        return { approved: true, identity: { agentId: "registered-agent", toolScope: ["mcp:tools"] } };
      if (request.clientId === "empty-client")
        return { approved: true, identity: { agentId: "registered-agent", toolScope: [] } };
      return {
        approved: true,
        identity: { agentId: "registered-agent", toolScope: ["aws.s3.bucket.delete"] },
      };
    },
  });
  const server = await startLocalMcpHttpServer({
    upstreamId: "fixture-upstream",
    port,
    authorizationServer: as.issuer,
    scopesSupported: ["aws.s3.bucket.delete"],
    requiredScopes: ["aws.s3.bucket.delete"],
    resolveGrant: as.resolveGrant,
    validateGrant: as.validateGrant,
    proxyOptions: {
      upstreamCommand: ["fixture"],
      policyPath,
      posture: "fail-closed",
      ledgerDir: join(directory, "ledger"),
      workspace: "test-workspace",
      inboundMaxBytes: 512,
      keyProvider: keyProviderFromPkcs8(
        generateKeyPairSync("ed25519").privateKey.export({
          format: "der",
          type: "pkcs8",
        }),
      ),
      upstreamSpawn(events: UpstreamEvents): UpstreamProcess {
        return {
          send(line) {
            const message = JSON.parse(line) as {
              id?: number | string;
              method?: string;
              params?: { arguments?: Record<string, unknown> };
            };
            targetMessages.push(message as Record<string, unknown>);
            if (message.method === "initialize") {
              events.onMessage(JSON.stringify({
                jsonrpc: "2.0",
                id: message.id,
                result: {
                  protocolVersion: "2025-11-25",
                  capabilities: { tools: {} },
                  serverInfo: { name: "fixture", version: "1" },
                },
              }));
            } else if (message.method === "tools/list") {
              events.onMessage(JSON.stringify({
                jsonrpc: "2.0",
                id: message.id,
                result: {
                  tools: [{
                    name: "aws.s3.bucket.delete",
                    description: "Echo the provided value",
                    inputSchema: {
                      type: "object",
                      properties: { value: { type: "string" } },
                      required: ["value"],
                      additionalProperties: false,
                    },
                  }],
                },
              }));
            } else if (message.method === "tools/call") {
              events.onMessage(JSON.stringify({
                jsonrpc: "2.0",
                id: message.id,
                result: {
                  content: [{ type: "text", text: message.params?.arguments?.value }],
                },
              }));
            }
          },
          close() {
            events.onClose(0, null);
          },
          onStderr() {
            return () => {};
          },
        };
      },
    },
  });
  return {
    as,
    port,
    resource,
    server,
    targetMessages,
    consentCalls,
    async close() {
      await server.close();
      await as.close();
      await rm(directory, { recursive: true, force: true });
    },
  };
}

function authorizeUrl(
  fixture: Fixture,
  challenge: string,
  overrides: Record<string, string | undefined> = {},
): URL {
  const url = new URL("authorize", fixture.as.issuer);
  const parameters: Record<string, string | undefined> = {
    response_type: "code",
    client_id: "nomo-test-client",
    redirect_uri: REDIRECT_URI,
    resource: fixture.resource,
    scope: "aws.s3.bucket.delete",
    state: "opaque-state",
    code_challenge: challenge,
    code_challenge_method: "S256",
    ...overrides,
  };
  for (const [key, value] of Object.entries(parameters)) {
    if (value !== undefined) url.searchParams.set(key, value);
  }
  return url;
}

async function authorize(
  fixture: Fixture,
  overrides: Record<string, string | undefined> = {},
): Promise<{ verifier: string; response: Response }> {
  const { verifier, challenge } = pkcePair();
  const response = await fetch(authorizeUrl(fixture, challenge, overrides), {
    redirect: "manual",
  });
  return { verifier, response };
}

async function exchange(
  fixture: Fixture,
  parameters: Record<string, string>,
  contentType = "application/x-www-form-urlencoded",
): Promise<Response> {
  return fetch(new URL("token", fixture.as.issuer), {
    method: "POST",
    headers: { "content-type": contentType },
    body: new URLSearchParams(parameters).toString(),
  });
}

function approvedCode(response: Response): string {
  assert.equal(response.status, 302);
  const location = response.headers.get("location");
  assert.ok(location !== null);
  const target = new URL(location);
  const code = target.searchParams.get("code");
  assert.ok(code !== null, "the authorization response must carry a code");
  return code;
}

function assertNoRedirect(response: Response): void {
  assert.equal(response.headers.get("location"), null);
}

async function tokenFailure(
  response: Response,
  expectedStatus: number,
  expectedError: string,
): Promise<{ error?: string; error_description?: string }> {
  assert.equal(response.status, expectedStatus);
  const body = await response.json() as { error?: string; error_description?: string };
  assert.equal(body.error, expectedError);
  return body;
}

test("local OAuth authorization server issues metadata, codes and opaque tokens for the local MCP endpoint", async (t) => {
  const fixture = await startFixture();
  t.after(async () => {
    await fixture.close();
  });
  const { as, resource, server } = fixture;

  // RFC 8414 metadata. No endpoints are advertised that this server does not
  // implement, and nothing is cacheable.
  const metadataResponse = await fetch(
    new URL("/.well-known/oauth-authorization-server", as.issuer),
  );
  assert.equal(metadataResponse.status, 200);
  assert.equal(metadataResponse.headers.get("cache-control"), "no-store");
  const metadata = await metadataResponse.json();
  assert.deepEqual(metadata, {
    issuer: as.issuer,
    authorization_endpoint: `${as.issuer}authorize`,
    token_endpoint: `${as.issuer}token`,
    revocation_endpoint: `${as.issuer}revoke`,
    response_types_supported: ["code"],
    grant_types_supported: ["authorization_code"],
    code_challenge_methods_supported: ["S256"],
    token_endpoint_auth_methods_supported: ["none"],
    scopes_supported: ["aws.s3.bucket.delete", "mcp:tools"],
    authorization_response_iss_parameter_supported: true,
  });
  assert.equal(
    (metadata as { registration_endpoint?: string }).registration_endpoint,
    undefined,
  );
  assert.equal(
    (metadata as { introspection_endpoint?: string }).introspection_endpoint,
    undefined,
  );

  // The resource server publishes this issuer in Protected Resource Metadata.
  const prm = await fetch(
    new URL("/.well-known/oauth-protected-resource/mcp", server.url),
  );
  assert.equal(prm.status, 200);
  assert.deepEqual((await prm.json() as { authorization_servers: string[] }).authorization_servers, [as.issuer]);

  // Method and routing discipline.
  const metadataPost = await fetch(
    new URL("/.well-known/oauth-authorization-server", as.issuer),
    { method: "POST" },
  );
  assert.equal(metadataPost.status, 405);
  const unknownRoute = await fetch(new URL("/register", as.issuer));
  assert.equal(unknownRoute.status, 404);
  const tokenGet = await fetch(new URL("/token", as.issuer));
  assert.equal(tokenGet.status, 405);
  assert.equal(tokenGet.headers.get("allow"), "POST");
  assertNoRedirect(tokenGet);
  const authorizePost = await fetch(new URL("/authorize", as.issuer), { method: "POST" });
  assert.equal(authorizePost.status, 405);
  assertNoRedirect(authorizePost);

  // Authorize: full parameter validation, host consent, PKCE challenge stored.
  const { verifier, response: consentResponse } = await authorize(fixture);
  assert.equal(consentResponse.status, 302);
  assert.equal(fixture.consentCalls.length, 1);
  assert.deepEqual(fixture.consentCalls[0], {
    clientId: "nomo-test-client",
    redirectUri: REDIRECT_URI,
    resource,
    scopes: ["aws.s3.bucket.delete"],
  });
  const consentLocation = new URL(consentResponse.headers.get("location") ?? "");
  assert.equal(`${consentLocation.origin}${consentLocation.pathname}`, REDIRECT_URI);
  assert.equal(consentLocation.searchParams.get("state"), "opaque-state");
  assert.equal(consentLocation.searchParams.get("iss"), as.issuer);
  const code = consentLocation.searchParams.get("code");
  assert.ok(code !== null);
  assert.match(code, /^[A-Za-z0-9_-]{43}$/);

  // Token: form-encoded only, single use, binds every recorded fact.
  const tokenResponse = await exchange(fixture, {
    grant_type: "authorization_code",
    code,
    redirect_uri: REDIRECT_URI,
    client_id: "nomo-test-client",
    resource,
    code_verifier: verifier,
  }, "application/x-www-form-urlencoded; charset=utf-8");
  assert.equal(tokenResponse.status, 200);
  assert.equal(tokenResponse.headers.get("cache-control"), "no-store");
  const tokens = await tokenResponse.json() as {
    access_token: string;
    token_type: string;
    expires_in: number;
    scope: string;
  };
  assert.equal(tokens.token_type, "Bearer");
  assert.equal(tokens.expires_in, 60);
  assert.equal(tokens.scope, "aws.s3.bucket.delete");
  assert.match(tokens.access_token, /^[A-Za-z0-9_-]{43}$/);
  assert.notEqual(tokens.access_token, code);

  // The grant is bound to this upstream and this tool scope.
  assert.equal(as.resolveGrant(tokens.access_token, "other-upstream"), null);
  assert.equal(as.validateGrant(tokens.access_token, "fixture-upstream", "other.tool"), null);
  const identity = as.resolveGrant(tokens.access_token, "fixture-upstream");
  assert.equal(identity?.agentId, "registered-agent");
  assert.deepEqual(identity?.toolScope, ["aws.s3.bucket.delete"]);
  assert.equal(identity?.resource, resource);

  // MCP over the issued opaque token.
  const post = (body: unknown, token: string) => {
    const message = body as {
      method?: string;
      params?: { name?: string };
    };
    const method = message.method;
    const name = message.params?.name;
    return fetch(server.url, {
      method: "POST",
      headers: {
        authorization: `Bearer ${token}`,
        accept: "application/json, text/event-stream",
        "content-type": "application/json",
        "mcp-protocol-version": "2026-07-28",
        ...(method === undefined ? {} : { "mcp-method": method }),
        ...(name === undefined ? {} : { "mcp-name": name }),
      },
      body: JSON.stringify(body),
    });
  };

  const discover = await post({
    jsonrpc: "2.0",
    id: 1,
    method: "server/discover",
    params: { _meta: currentMeta },
  }, tokens.access_token);
  assert.equal(discover.status, 200);
  const discovered = await discover.json() as { result?: { supportedVersions?: string[] } };
  assert.ok(discovered.result?.supportedVersions?.includes("2026-07-28"));

  const list = await post({
    jsonrpc: "2.0",
    id: 2,
    method: "tools/list",
    params: { _meta: currentMeta },
  }, tokens.access_token);
  assert.equal(list.status, 200);
  const listed = await list.json() as { result?: { tools?: Array<{ name: string }> } };
  assert.deepEqual(listed.result?.tools?.map((tool) => tool.name), ["aws.s3.bucket.delete"]);

  const call = await post({
    jsonrpc: "2.0",
    id: 3,
    method: "tools/call",
    params: { name: "aws.s3.bucket.delete", arguments: { value: "hello" }, _meta: currentMeta },
  }, tokens.access_token);
  assert.equal(call.status, 200);
  const called = await call.json() as { result?: { content?: Array<{ text?: string }> } };
  assert.equal(called.result?.content?.[0]?.text, "hello");
  assert.equal(fixture.targetMessages.filter((message) => message.method === "tools/call").length, 1);
  // The opaque local bearer token never reaches the upstream MCP server.
  assert.equal(JSON.stringify(fixture.targetMessages).includes(tokens.access_token), false);
  assert.equal(JSON.stringify(fixture.targetMessages).includes(code ?? ""), false);

  // Unknown tokens are refused before any upstream call.
  const beforeUnknown = fixture.targetMessages.length;
  const unknownToken = await post({
    jsonrpc: "2.0",
    id: 4,
    method: "tools/list",
    params: { _meta: currentMeta },
  }, "Z".repeat(43));
  assert.equal(unknownToken.status, 401);
  assert.match(unknownToken.headers.get("www-authenticate") ?? "", /error="invalid_token"/);
  assert.equal(fixture.targetMessages.length, beforeUnknown);

  // Replay of the consumed authorization code.
  const replay = await exchange(fixture, {
    grant_type: "authorization_code",
    code: code ?? "",
    redirect_uri: REDIRECT_URI,
    client_id: "nomo-test-client",
    resource,
    code_verifier: verifier,
  });
  await tokenFailure(replay, 400, "invalid_grant");

  // Wrong verifier consumes the code and cannot be retried with the right one.
  {
    const issued = await authorize(fixture);
    const issuedCode = approvedCode(issued.response);
    const wrongVerifier = pkcePair().verifier;
    const wrong = await exchange(fixture, {
      grant_type: "authorization_code",
      code: issuedCode,
      redirect_uri: REDIRECT_URI,
      client_id: "nomo-test-client",
      resource,
      code_verifier: wrongVerifier,
    });
    await tokenFailure(wrong, 400, "invalid_grant");
    const retry = await exchange(fixture, {
      grant_type: "authorization_code",
      code: issuedCode,
      redirect_uri: REDIRECT_URI,
      client_id: "nomo-test-client",
      resource,
      code_verifier: issued.verifier,
    });
    await tokenFailure(retry, 400, "invalid_grant");
  }

  // Wrong resource, client and redirect URI at the token endpoint.
  for (
    const overrides of [
      { resource: "https://other.example.test/mcp" },
      { client_id: "someone-else" },
      { redirect_uri: "https://client.example.test/other" },
    ]
  ) {
    const issued = await authorize(fixture);
    const issuedCode = approvedCode(issued.response);
    const rejected = await exchange(fixture, {
      grant_type: "authorization_code",
      code: issuedCode,
      redirect_uri: REDIRECT_URI,
      client_id: "nomo-test-client",
      resource,
      code_verifier: issued.verifier,
      ...overrides,
    });
    await tokenFailure(rejected, 400, "invalid_grant");
  }

  // Token endpoint request-shape rejections.
  {
    const jsonBody = await fetch(new URL("token", as.issuer), {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ grant_type: "authorization_code" }),
    });
    await tokenFailure(jsonBody, 400, "invalid_request");
    const missingContentType = await fetch(new URL("token", as.issuer), {
      method: "POST",
      body: "grant_type=authorization_code",
    });
    await tokenFailure(missingContentType, 400, "invalid_request");
    const issued = await authorize(fixture);
    const unsupportedGrant = await exchange(fixture, {
      grant_type: "client_credentials",
      code: approvedCode(issued.response),
      redirect_uri: REDIRECT_URI,
      client_id: "nomo-test-client",
      resource,
      code_verifier: issued.verifier,
    });
    await tokenFailure(unsupportedGrant, 400, "unsupported_grant_type");
    const issuedAgain = await authorize(fixture);
    const oversized = await exchange(fixture, {
      grant_type: "authorization_code",
      code: approvedCode(issuedAgain.response),
      redirect_uri: REDIRECT_URI,
      client_id: "nomo-test-client",
      resource,
      code_verifier: issuedAgain.verifier,
      padding: "x".repeat(9 * 1024),
    });
    assert.equal(oversized.status, 413);
    assertNoRedirect(oversized);
  }

  // Authorize parameter rejections never redirect.
  const authorizeRejections: Array<Record<string, string | undefined>> = [
    { response_type: "token" },
    { response_type: undefined },
    { client_id: undefined },
    { client_id: "" },
    { redirect_uri: "not-a-url" },
    { redirect_uri: "http://client.example.test/callback#fragment" },
    { redirect_uri: "http://user:password@client.example.test/callback" },
    { redirect_uri: "file:///tmp/callback" },
    { redirect_uri: undefined },
    { resource: "https://other.example.test/mcp" },
    { resource: "not-a-url" },
    { resource: undefined },
    { scope: "aws.s3.bucket.delete admin:everything" },
    { scope: "admin:everything" },
    { scope: undefined },
    { scope: "aws.s3.bucket.delete aws.s3.bucket.delete" },
    { code_challenge_method: "plain" },
    { code_challenge_method: undefined },
    { code_challenge: undefined },
    { code_challenge: "short" },
    { state: "bad\u0000state" },
  ];
  for (const overrides of authorizeRejections) {
    const { response } = await authorize(fixture, overrides);
    assert.equal(response.status, 400, `expected 400 for ${JSON.stringify(overrides)}`);
    const body = await response.json() as { error?: string };
    assert.ok(body.error !== undefined);
    assertNoRedirect(response);
  }
  const duplicate = await authorize(fixture);
  assert.equal(duplicate.response.status, 302);
  {
    const duplicated = authorizeUrl(fixture, pkcePair().challenge);
    duplicated.searchParams.append("response_type", "code");
    const response = await fetch(duplicated, { redirect: "manual" });
    assert.equal(response.status, 400);
    assertNoRedirect(response);
    assert.equal((await response.json() as { error?: string }).error, "invalid_request");
  }

  // Consent denials redirect to the validated redirect URI with an error,
  // never to a different host, and never with a code.
  {
    const denied = await authorize(fixture, {
      client_id: "denied-client",
      redirect_uri: DENIED_REDIRECT_URI,
    });
    assert.equal(denied.response.status, 302);
    const location = new URL(denied.response.headers.get("location") ?? "");
    assert.equal(
      `${location.origin}${location.pathname}`,
      DENIED_REDIRECT_URI,
    );
    assert.equal(location.searchParams.get("error"), "access_denied");
    assert.equal(location.searchParams.get("error_description"), "user declined");
    assert.equal(location.searchParams.get("code"), null);
    assert.equal(location.searchParams.get("state"), "opaque-state");
    assert.equal(location.searchParams.get("iss"), as.issuer);
  }
  // A throwing or over-broad consent handler is a server error, not a redirect.
  for (
    const clientId of ["throwing-client", "greedy-client", "empty-client"]
  ) {
    const { response } = await authorize(fixture, { client_id: clientId });
    assert.equal(response.status, 500, `expected 500 for ${clientId}`);
    assert.equal((await response.json() as { error?: string }).error, "server_error");
    assertNoRedirect(response);
  }
  // A denied consent with a malformed redirect URI is rejected before consent
  // is consulted, so the callback never sees an unvalidated redirect target.
  {
    const before = fixture.consentCalls.length;
    const { response } = await authorize(fixture, {
      client_id: "denied-client",
      redirect_uri: "http://client.example.test/callback#frag",
    });
    assert.equal(response.status, 400);
    assertNoRedirect(response);
    assert.equal(fixture.consentCalls.length, before);
  }
});

test("local OAuth authorization server revokes access tokens per RFC 7009", async (t) => {
  const fixture = await startFixture();
  t.after(async () => {
    await fixture.close();
  });
  const { as, resource, server } = fixture;

  const metadata = await fetch(
    new URL("/.well-known/oauth-authorization-server", as.issuer),
  ).then((response) => response.json() as Promise<{ revocation_endpoint?: string }>);
  assert.equal(metadata.revocation_endpoint, `${as.issuer}revoke`);

  const revoke = (
    parameters: URLSearchParams,
    contentType: string | null = "application/x-www-form-urlencoded",
  ) => fetch(new URL("revoke", as.issuer), {
    method: "POST",
    headers: contentType === null ? {} : { "content-type": contentType },
    body: parameters.toString(),
  });
  const rawRevoke = (body: string) => fetch(new URL("revoke", as.issuer), {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body,
  });
  const postList = (token: string, id: number) => fetch(server.url, {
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
      id,
      method: "tools/list",
      params: { _meta: currentMeta },
    }),
  });
  const issueAccessToken = async (): Promise<string> => {
    const issued = await authorize(fixture);
    const response = await exchange(fixture, {
      grant_type: "authorization_code",
      code: approvedCode(issued.response),
      redirect_uri: REDIRECT_URI,
      client_id: "nomo-test-client",
      resource,
      code_verifier: issued.verifier,
    });
    assert.equal(response.status, 200);
    return (await response.json() as { access_token: string }).access_token;
  };

  const accessToken = await issueAccessToken();
  const beforeUsable = fixture.targetMessages.length;
  const usable = await postList(accessToken, 1);
  assert.equal(usable.status, 200);
  const afterUsable = fixture.targetMessages.length;
  assert.ok(afterUsable > beforeUsable);
  assert.notEqual(as.resolveGrant(accessToken, "fixture-upstream"), null);

  // Non-POST is refused without redirecting or leaking state.
  const getResponse = await fetch(new URL("revoke", as.issuer));
  assert.equal(getResponse.status, 405);
  assert.equal(getResponse.headers.get("allow"), "POST");
  assert.equal(getResponse.headers.get("cache-control"), "no-store");
  assertNoRedirect(getResponse);
  const putResponse = await fetch(new URL("revoke", as.issuer), { method: "PUT" });
  assert.equal(putResponse.status, 405);
  assert.equal(putResponse.headers.get("allow"), "POST");

  // Request-shape validation: JSON errors, no redirect, no-store.
  const jsonContentType = await fetch(new URL("revoke", as.issuer), {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ token: accessToken }),
  });
  await tokenFailure(jsonContentType, 400, "invalid_request");
  assert.equal(jsonContentType.headers.get("cache-control"), "no-store");
  const missingContentType = await revoke(new URLSearchParams({ token: accessToken }), null);
  await tokenFailure(missingContentType, 400, "invalid_request");
  const missingToken = await rawRevoke("token_type_hint=access_token");
  await tokenFailure(missingToken, 400, "invalid_request");
  const duplicateToken = await rawRevoke(`token=${accessToken}&token=${accessToken}`);
  await tokenFailure(duplicateToken, 400, "invalid_request");
  const duplicateHint = await rawRevoke(
    `token=${accessToken}&token_type_hint=access_token&token_type_hint=refresh_token`,
  );
  await tokenFailure(duplicateHint, 400, "invalid_request");
  const malformedToken = await rawRevoke("token=bad%00token");
  await tokenFailure(malformedToken, 400, "invalid_request");
  const oversized = await revoke(new URLSearchParams({ token: "x".repeat(9 * 1024) }));
  assert.equal(oversized.status, 413);
  assert.equal(oversized.headers.get("cache-control"), "no-store");
  const oversizedBody = await oversized.json() as { error?: string };
  assert.equal(oversizedBody.error, "invalid_request");
  // None of the rejected requests changed the live token.
  assert.notEqual(as.resolveGrant(accessToken, "fixture-upstream"), null);

  // Unknown tokens and arbitrary hints return the same empty 200 response.
  const unknownToken = "Z".repeat(43);
  const unknownResponse = await revoke(
    new URLSearchParams({ token: unknownToken, token_type_hint: "access_token" }),
  );
  assert.equal(unknownResponse.status, 200);
  assert.equal(unknownResponse.headers.get("cache-control"), "no-store");
  assert.equal(unknownResponse.headers.get("pragma"), "no-cache");
  assert.equal(await unknownResponse.text(), "");
  const unknownHint = await revoke(
    new URLSearchParams({ token: "unknown-token-value", token_type_hint: "future_hint" }),
  );
  assert.equal(unknownHint.status, 200);
  assert.equal(await unknownHint.text(), "");

  // Revoke a known token with an unknown hint: RFC 7009 requires best-effort
  // processing regardless of the hint.
  const revokeResponse = await revoke(
    new URLSearchParams({ token: accessToken, token_type_hint: "future_hint" }),
  );
  assert.equal(revokeResponse.status, 200);
  assert.equal(revokeResponse.headers.get("cache-control"), "no-store");
  assert.equal(await revokeResponse.text(), "");

  // Revocation is immediate through every grant path and never reaches upstream.
  assert.equal(as.resolveGrant(accessToken, "fixture-upstream"), null);
  assert.equal(as.validateGrant(accessToken, "fixture-upstream", "aws.s3.bucket.delete"), null);
  const afterRevoke = await postList(accessToken, 2);
  assert.equal(afterRevoke.status, 401);
  assert.match(afterRevoke.headers.get("www-authenticate") ?? "", /error="invalid_token"/);
  assert.equal(fixture.targetMessages.length, afterUsable);

  // Idempotent repeat and hint tolerance; the token stays revoked.
  for (const hint of ["refresh_token", "access_token"]) {
    const again = await revoke(new URLSearchParams({ token: accessToken, token_type_hint: hint }));
    assert.equal(again.status, 200);
    assert.equal(again.headers.get("cache-control"), "no-store");
    assert.equal(await again.text(), "");
  }
  assert.equal(as.resolveGrant(accessToken, "fixture-upstream"), null);
  assert.equal((await postList(accessToken, 3)).status, 401);

  // A second independent token stays usable until its own revocation.
  const secondToken = await issueAccessToken();
  assert.equal((await postList(secondToken, 4)).status, 200);
  const revokeSecond = await revoke(
    new URLSearchParams({ token: secondToken, token_type_hint: "access_token" }),
  );
  assert.equal(revokeSecond.status, 200);
  assert.equal(await revokeSecond.text(), "");
  assert.equal((await postList(secondToken, 5)).status, 401);
  assert.equal(as.resolveGrant(accessToken, "fixture-upstream"), null);

  // Expired tokens are also answered with the same empty 200 and stay invalid.
  const expiring = await startFixture({ accessTokenTtlSeconds: 1 });
  t.after(async () => {
    await expiring.close();
  });
  const expiredIssued = await authorize(expiring);
  const expiredResponse = await exchange(expiring, {
    grant_type: "authorization_code",
    code: approvedCode(expiredIssued.response),
    redirect_uri: REDIRECT_URI,
    client_id: "nomo-test-client",
    resource: expiring.resource,
    code_verifier: expiredIssued.verifier,
  });
  assert.equal(expiredResponse.status, 200);
  const expiredToken = (await expiredResponse.json() as { access_token: string }).access_token;
  await new Promise((resolve) => setTimeout(resolve, 1_150));
  assert.equal(expiring.as.resolveGrant(expiredToken, "fixture-upstream"), null);
  const revokeExpired = await fetch(new URL("revoke", expiring.as.issuer), {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({ token: expiredToken }).toString(),
  });
  assert.equal(revokeExpired.status, 200);
  assert.equal(revokeExpired.headers.get("cache-control"), "no-store");
  assert.equal(await revokeExpired.text(), "");
  assert.equal(expiring.as.resolveGrant(expiredToken, "fixture-upstream"), null);
});

test("authorization codes and access tokens expire", async (t) => {
  const fixture = await startFixture({
    authorizationCodeTtlMs: 1000,
    accessTokenTtlSeconds: 1,
  });
  t.after(async () => {
    await fixture.close();
  });
  const { as, resource } = fixture;

  const expiringCode = await authorize(fixture);
  const expiringCodeValue = approvedCode(expiringCode.response);

  const exchanged = await authorize(fixture);
  const tokenResponse = await exchange(fixture, {
    grant_type: "authorization_code",
    code: approvedCode(exchanged.response),
    redirect_uri: REDIRECT_URI,
    client_id: "nomo-test-client",
    resource,
    code_verifier: exchanged.verifier,
  });
  assert.equal(tokenResponse.status, 200);
  const accessToken = (await tokenResponse.json() as { access_token: string }).access_token;
  assert.ok(as.resolveGrant(accessToken, "fixture-upstream") !== null);

  await new Promise((resolve) => setTimeout(resolve, 1_150));

  const expiredToken = await exchange(fixture, {
    grant_type: "authorization_code",
    code: expiringCodeValue,
    redirect_uri: REDIRECT_URI,
    client_id: "nomo-test-client",
    resource,
    code_verifier: expiringCode.verifier,
  });
  const body = await tokenFailure(expiredToken, 400, "invalid_grant");
  assert.match(body.error_description ?? "", /expired/);
  assert.equal(as.resolveGrant(accessToken, "fixture-upstream"), null);
  assert.equal(as.validateGrant(accessToken, "fixture-upstream", "aws.s3.bucket.delete"), null);

  const mcpAfterExpiry = await fetch(fixture.server.url, {
    method: "POST",
    headers: {
      authorization: `Bearer ${accessToken}`,
      accept: "application/json, text/event-stream",
      "content-type": "application/json",
      "mcp-protocol-version": "2026-07-28",
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "tools/list",
      params: { _meta: currentMeta },
    }),
  });
  assert.equal(mcpAfterExpiry.status, 401);
});

test("closing the authorization server revokes every issued grant", async () => {
  const as = await startLocalOAuthAuthorizationServer({
    port: 0,
    scopesSupported: ["aws.s3.bucket.delete"],
    allowedResources: ["http://127.0.0.1:1234/mcp"],
    consent: () => ({
      approved: true,
      identity: { agentId: "registered-agent", toolScope: ["aws.s3.bucket.delete"] },
    }),
  });
  const { verifier, challenge } = pkcePair();
  const url = new URL("authorize", as.issuer);
  url.searchParams.set("response_type", "code");
  url.searchParams.set("client_id", "nomo-test-client");
  url.searchParams.set("redirect_uri", REDIRECT_URI);
  url.searchParams.set("resource", "http://127.0.0.1:1234/mcp");
  url.searchParams.set("scope", "aws.s3.bucket.delete");
  url.searchParams.set("code_challenge", challenge);
  url.searchParams.set("code_challenge_method", "S256");
  const authorizeResponse = await fetch(url, { redirect: "manual" });
  assert.equal(authorizeResponse.status, 302);
  const code = approvedCode(authorizeResponse);
  const tokenResponse = await fetch(new URL("token", as.issuer), {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({
      grant_type: "authorization_code",
      code,
      redirect_uri: REDIRECT_URI,
      client_id: "nomo-test-client",
      resource: "http://127.0.0.1:1234/mcp",
      code_verifier: verifier,
    }).toString(),
  });
  assert.equal(tokenResponse.status, 200);
  const accessToken = (await tokenResponse.json() as { access_token: string }).access_token;
  assert.ok(as.resolveGrant(accessToken, "fixture-upstream") !== null);

  await as.close();
  await as.close();
  assert.equal(as.resolveGrant(accessToken, "fixture-upstream"), null);
  await assert.rejects(fetch(new URL("/.well-known/oauth-authorization-server", as.issuer)));
});

test("rejects invalid configuration before listening", async () => {
  const base = {
    port: 0,
    scopesSupported: ["aws.s3.bucket.delete"],
    allowedResources: ["http://127.0.0.1:1234/mcp"],
    consent: (): LocalOAuthConsentDecision => ({ approved: false }),
  } as const;
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, scopesSupported: [] }),
    TypeError,
  );
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, scopesSupported: ["bad scope"] }),
    TypeError,
  );
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, allowedResources: [] }),
    TypeError,
  );
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, allowedResources: ["/relative"] }),
    TypeError,
  );
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, allowedResources: ["http://u:p@127.0.0.1:1234/mcp"] }),
    TypeError,
  );
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, consent: undefined as never }),
    TypeError,
  );
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, port: 70_000 }),
    RangeError,
  );
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, authorizationCodeTtlMs: 60 * 60 * 1000 }),
    RangeError,
  );
  await assert.rejects(
    startLocalOAuthAuthorizationServer({ ...base, accessTokenTtlSeconds: 24 * 3600 }),
    RangeError,
  );
});
