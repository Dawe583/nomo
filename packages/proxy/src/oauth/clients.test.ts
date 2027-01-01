import assert from "node:assert/strict";
import test from "node:test";

import {
  createInMemoryLocalOAuthClientStore,
  isSafeLocalOAuthRedirectUri,
  validateLocalOAuthClient,
} from "./clients.ts";

test("registered redirect URIs allow HTTPS and HTTP loopback only", () => {
  for (const uri of [
    "https://client.example.test/callback",
    "https://client.example.test/callback?tenant=one",
    "http://127.0.0.1:43123/callback",
    "http://127.0.0.1/callback",
    "http://[::1]:43123/callback",
    "http://localhost:43123/callback",
  ]) {
    assert.equal(isSafeLocalOAuthRedirectUri(uri), true, uri);
  }
  for (const uri of [
    "",
    "/callback",
    "//client.example.test/callback",
    "http://client.example.test/callback",
    "http://192.168.1.10/callback",
    "http://127.0.0.1.example.test/callback",
    "http://localhost.example.test/callback",
    "http://0.0.0.0/callback",
    "javascript:alert(1)",
    "data:text/plain,hello",
    "file:///tmp/callback",
    "com.example.app:/callback",
    "https://client.example.test/callback#fragment",
    "https://client.example.test/callback#",
    "https://user:password@client.example.test/callback",
    "https://@client.example.test/callback",
    "https://*.example.test/callback",
    "https://client.example.test\\@evil.example.test/callback",
    " https://client.example.test/callback",
    "https://client.example.test/call\nback",
    "https:client.example.test/callback",
    `https://client.example.test/${"a".repeat(2048)}`,
  ]) {
    assert.equal(isSafeLocalOAuthRedirectUri(uri), false, JSON.stringify(uri));
  }
});

test("client registration validates identifiers and redirect lists", () => {
  for (const invalid of [
    null,
    {},
    { clientId: "", redirectUris: ["https://client.example.test/cb"] },
    { clientId: " padded", redirectUris: ["https://client.example.test/cb"] },
    { clientId: "x".repeat(257), redirectUris: ["https://client.example.test/cb"] },
    { clientId: "client", redirectUris: [] },
    { clientId: "client", redirectUris: "https://client.example.test/cb" },
    { clientId: "client", redirectUris: ["http://client.example.test/cb"] },
    {
      clientId: "client",
      redirectUris: ["https://client.example.test/cb", "https://client.example.test/cb"],
    },
    { clientId: "client", redirectUris: ["https://client.example.test/cb"], clientName: "" },
  ]) {
    assert.throws(() => validateLocalOAuthClient(invalid), TypeError);
  }
});

test("in-memory client store keeps immutable copies and never overwrites registrations", () => {
  const redirects = ["https://CLIENT.example.test:443/callback"];
  const store = createInMemoryLocalOAuthClientStore([
    { clientId: "__proto__", redirectUris: redirects, clientName: "Test client" },
  ]);
  redirects[0] = "https://evil.example.test/callback";

  const found = store.get("__proto__");
  assert.deepEqual(found, {
    clientId: "__proto__",
    redirectUris: ["https://CLIENT.example.test:443/callback"],
    clientName: "Test client",
  });
  assert.ok(Object.isFrozen(found));
  assert.ok(Object.isFrozen(found?.redirectUris));

  assert.throws(
    () => store.register({
      clientId: "__proto__",
      redirectUris: ["https://evil.example.test/callback"],
    }),
    /already registered/,
  );
  assert.equal(store.get("unknown"), undefined);
  assert.equal(store.delete("__proto__"), true);
  assert.equal(store.delete("__proto__"), false);
  assert.equal(store.get("__proto__"), undefined);

  store.register({ clientId: "next", redirectUris: ["http://127.0.0.1:1234/cb"] });
  assert.equal(store.get("next")?.clientId, "next");
  assert.throws(() => createInMemoryLocalOAuthClientStore([
    { clientId: "same", redirectUris: ["https://client.example.test/cb"] },
    { clientId: "same", redirectUris: ["https://client.example.test/cb"] },
  ]));
});

test("in-memory client store is bounded", () => {
  const clients = Array.from({ length: 1024 }, (_, i) => ({
    clientId: `client-${i}`,
    redirectUris: ["https://client.example.test/cb"],
  }));
  const store = createInMemoryLocalOAuthClientStore(clients);
  assert.throws(
    () => store.register({ clientId: "overflow", redirectUris: ["https://client.example.test/cb"] }),
    RangeError,
  );
  assert.equal(store.get("overflow"), undefined);
});
