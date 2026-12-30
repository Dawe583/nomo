import assert from "node:assert/strict";
import test from "node:test";

import type { LocalOAuthClient, LocalOAuthClientStore } from "./clients.ts";
import { createInMemoryLocalOAuthClientStore } from "./clients.ts";
import { startLocalOAuthAuthorizationServer } from "../transport/local-oauth-authorization-server.ts";
import {
  READ,
  REDIRECT,
  UPSTREAM,
  WRITE,
  expectError,
  form,
  readBody,
  startAuth,
} from "../transport/oauth-conformance-fixture.ts";

const SECOND_REDIRECT = "https://client.example.test/second";
const clients: LocalOAuthClient[] = [
  { clientId: "conformance-client", redirectUris: [REDIRECT, SECOND_REDIRECT] },
  { clientId: "other-client", redirectUris: ["https://other.example.test/callback"] },
];

test("registered client completes authorization for each registered redirect", async (t) => {
  const f = await startAuth(t, { clients });
  for (const redirect of [REDIRECT, SECOND_REDIRECT]) {
    const issued = await f.issue({ redirect_uri: redirect });
    const grant = f.as.resolveGrant(issued.token, UPSTREAM);
    assert.equal(grant?.clientId, "conformance-client");
    assert.equal(f.as.validateGrant(issued.token, UPSTREAM, READ)?.clientId, "conformance-client");
  }
  assert.equal(f.consentCalls.length, 2);
});

test("unknown clients and unregistered or unsafe redirects are rejected before consent", async (t) => {
  const f = await startAuth(t, { clients });
  const cases: Array<Record<string, string>> = [
    { client_id: "unknown" },
    { client_id: "CONFORMANCE-CLIENT" },
    { redirect_uri: "https://other.example.test/callback" },
    { client_id: "other-client", redirect_uri: REDIRECT },
    { redirect_uri: `${REDIRECT}/` },
    { redirect_uri: `${REDIRECT}?extra=1` },
    { redirect_uri: "http://127.0.0.1:43124/callback" },
    { redirect_uri: "http://localhost:43123/callback" },
    { redirect_uri: "HTTPS://client.example.test/second" },
    { redirect_uri: "https://client.example.test:443/second" },
    { redirect_uri: `${REDIRECT}#fragment` },
    { redirect_uri: "http://client.example.test/callback" },
    { redirect_uri: "javascript:alert(1)" },
  ];
  for (const overrides of cases) {
    const { response } = await f.authorize(overrides);
    await expectError(response, 400, "invalid_request", JSON.stringify(overrides));
  }
  assert.equal(f.consentCalls.length, 0);
});

test("registered mode rejects all clients when no client is registered", async (t) => {
  const f = await startAuth(t, { clientMode: "registered" });
  const { response } = await f.authorize();
  await expectError(response, 400, "invalid_request");
  assert.equal(f.consentCalls.length, 0);
});

test("token endpoint binds registered codes to the exact client and redirect", async (t) => {
  const original = "https://CLIENT.example.test:443/callback";
  const f = await startAuth(t, {
    clients: [
      { clientId: "conformance-client", redirectUris: [original, REDIRECT] },
      { clientId: "other-client", redirectUris: [REDIRECT] },
    ],
  });

  const issued = await f.authorize({ redirect_uri: original });
  assert.equal(issued.response.status, 302);
  await issued.response.text();
  const code = new URL(issued.response.headers.get("location") ?? "").searchParams.get("code");
  assert.ok(code !== null);
  const base = {
    grant_type: "authorization_code",
    redirect_uri: original,
    client_id: "conformance-client",
    resource: f.resource,
    code_verifier: issued.verifier,
  };
  await expectError(
    await f.exchange({ ...base, code, redirect_uri: new URL(original).href }),
    400,
    "invalid_grant",
  );

  for (const overrides of [
    { client_id: "other-client" },
    { client_id: "unknown" },
    { redirect_uri: original },
  ] as Record<string, string>[]) {
    const parameters = await f.code();
    await expectError(await f.exchange({ ...parameters, ...overrides }), 400, "invalid_grant");
    // A mismatched attempt consumes the code.
    await expectError(await f.exchange(parameters), 400, "invalid_grant");
  }

  const valid = await f.authorize({ redirect_uri: original });
  assert.equal(valid.response.status, 302);
  await valid.response.text();
  const validCode = new URL(valid.response.headers.get("location") ?? "").searchParams.get("code");
  assert.ok(validCode !== null);
  const response = await f.exchange({ ...base, code: validCode, code_verifier: valid.verifier });
  assert.equal(response.status, 200);
  const token = (await readBody(response)).access_token as string;
  assert.equal(f.as.resolveGrant(token, UPSTREAM)?.clientId, "conformance-client");
});

test("removing a registered client invalidates its pending codes and access tokens", async (t) => {
  const store = createInMemoryLocalOAuthClientStore(clients);
  const f = await startAuth(t, { clientStore: store });
  const issued = await f.issue({ scope: `${READ} ${WRITE}` });
  const pending = await f.code();
  const other = await f.issue({
    client_id: "other-client",
    redirect_uri: "https://other.example.test/callback",
  });

  store.delete("conformance-client");
  assert.equal(f.as.resolveGrant(issued.token, UPSTREAM), null);
  assert.equal(f.as.validateGrant(issued.token, UPSTREAM, READ), null);
  await expectError(await f.exchange(pending), 400, "invalid_grant");
  assert.equal(f.as.resolveGrant(other.token, UPSTREAM)?.clientId, "other-client");

  const revoked = await form(f.as, "revoke", { token: other.token });
  assert.equal(revoked.status, 200);
  await revoked.text();
  assert.equal(f.as.resolveGrant(other.token, UPSTREAM), null);
});

test("client removal while consent is pending prevents code issuance", async (t) => {
  const store = createInMemoryLocalOAuthClientStore(clients);
  const f = await startAuth(t, {
    clientStore: store,
    decision: () => {
      store.delete("conformance-client");
      return { approved: true, identity: { agentId: "conformance-agent", toolScope: [READ] } };
    },
  });
  const { response } = await f.authorize({ scope: READ });
  await expectError(response, 400, "invalid_request");
});

test("custom client store failures and invalid records fail closed", async (t) => {
  let mode: "ok" | "throw" | "mismatch" | "unsafe" = "ok";
  const store: LocalOAuthClientStore = {
    get(clientId) {
      if (mode === "throw") throw new Error("private storage details");
      if (mode === "mismatch") return { clientId: "other-client", redirectUris: [REDIRECT] };
      if (mode === "unsafe") return { clientId, redirectUris: ["http://evil.example.test/cb"] };
      return { clientId, redirectUris: [REDIRECT] };
    },
    register() {},
    delete() { return false; },
  };
  const f = await startAuth(t, { clientStore: store });
  const issued = await f.issue();
  const pending = await f.code();

  for (const next of ["throw", "mismatch", "unsafe"] as const) {
    mode = next;
    const { response } = await f.authorize({
      redirect_uri: next === "unsafe" ? "http://evil.example.test/cb" : REDIRECT,
    });
    const body = await expectError(response, 503, "temporarily_unavailable");
    assert.equal(JSON.stringify(body).includes("private storage details"), false);
    assert.equal(f.as.resolveGrant(issued.token, UPSTREAM), null);
  }
  assert.equal(f.consentCalls.length, 2);
  mode = "throw";
  await expectError(await f.exchange(pending), 503, "temporarily_unavailable");
});

test("legacy compatibility preserves unregistered clients and is explicit or transitional", async (t) => {
  for (const options of [{}, { clientMode: "legacy" as const }]) {
    const f = await startAuth(t, options);
    const issued = await f.issue({
      client_id: "unregistered-client",
      redirect_uri: "http://legacy.example.test/callback",
    });
    assert.ok(f.as.resolveGrant(issued.token, UPSTREAM) !== null);
    assert.equal(f.consentCalls.length, 1);
  }
});

test("conflicting or invalid client configuration is rejected at startup", async () => {
  const base = {
    scopesSupported: [READ],
    allowedResources: ["http://127.0.0.1:1234/mcp"],
    consent: () => ({ approved: false as const }),
  };
  const store = createInMemoryLocalOAuthClientStore();
  const invalid = [
    { clients, clientStore: store },
    { clientMode: "legacy" as const, clients },
    { clientMode: "legacy" as const, clientStore: store },
    { clientMode: "unknown" as never },
    { clients: [clients[0]!, clients[0]!] },
    { clients: [{ clientId: "bad", redirectUris: ["http://client.example.test/cb"] }] },
    { clientStore: {} as LocalOAuthClientStore },
  ];
  for (const options of invalid) {
    await assert.rejects(async () => {
      const server = await startLocalOAuthAuthorizationServer({ ...base, ...options });
      await server.close();
    }, TypeError);
  }
});
