import test from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, sign } from "node:crypto";
import { mkdtemp, readFile, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ChatGptProvider, chatGptAccessToken, planUsageBody, signInWithChatGpt } from "./chatgpt.ts";

const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const jwks = { keys: [{ ...publicKey.export({ format: "jwk" }), kid: "test" }] };

function idToken(claims: object): string {
  const part = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const body = `${part({ alg: "RS256", kid: "test" })}.${part(claims)}`;
  return `${body}.${sign("RSA-SHA256", Buffer.from(body), privateKey).toString("base64url")}`;
}

/** Plays OpenAI's side: the authorization redirect, token exchange and keys. */
async function signIn(scope: string, expiresIn = 3600) {
  const directory = await mkdtemp(join(tmpdir(), "nomo-chatgpt-"));
  let nonce = "";
  const forms: URLSearchParams[] = [];
  const request = (async (url: string | URL, init?: RequestInit) => {
    if (String(url).endsWith("jwks.json")) return Response.json(jwks);
    const form = new URLSearchParams(String(init?.body));
    forms.push(form);
    return Response.json({
      access_token: `access-${forms.length}`,
      refresh_token: `refresh-${forms.length}`,
      expires_in: expiresIn,
      scope,
      id_token: idToken({ iss: "https://auth.openai.com", aud: "oaiapp_test", exp: Date.now() / 1000 + 600, nonce, sub: "user-1" }),
    });
  }) as typeof fetch;
  const done = signInWithChatGpt(directory, () => {}, {
    request,
    open: (link) => {
      const query = new URL(link).searchParams;
      nonce = query.get("nonce")!;
      assert.equal(query.get("client_id"), "dynamic_agent_client");
      assert.equal(query.get("code_challenge_method"), "S256");
      const back = new URL(query.get("redirect_uri")!);
      back.search = new URLSearchParams({ code: "abc", state: query.get("state")!, client_id: "oaiapp_test" }).toString();
      void fetch(back);
    },
  });
  return { directory, request, forms, done };
}

test("sign-in stores an owner-only account and refreshes with the issued client", async () => {
  const flow = await signIn("openid chatgpt.tokens.use.direct", 1);
  await flow.done;
  const file = join(flow.directory, "account.json");
  assert.equal((await stat(file)).mode & 0o777, 0o600);
  assert.equal(await chatGptAccessToken(flow.directory, flow.request), "access-2");
  assert.equal(flow.forms[1]!.get("grant_type"), "refresh_token");
  assert.equal(flow.forms[1]!.get("client_id"), "oaiapp_test");
  assert.match(await readFile(file, "utf8"), /refresh-2/);
});

test("an account without plan usage is not saved", async () => {
  const flow = await signIn("openid profile");
  await assert.rejects(flow.done, /plan usage was not allowed/);
  await assert.rejects(readFile(join(flow.directory, "account.json")), /ENOENT/);
});

test("requests follow the plan-usage rules", async () => {
  const body = planUsageBody({
    model: "m",
    max_output_tokens: 100,
    stream: false,
    input: [{ type: "function_call", name: "t" }],
    tools: [{ type: "function", name: "t" }],
  }) as { tools: Array<{ type: string }>; input: Array<{ namespace?: string }> } & Record<string, unknown>;
  assert.equal(body.max_output_tokens, undefined);
  assert.equal(body.store, false);
  assert.equal(body.stream, true);
  assert.equal(body.tools[0]!.type, "namespace");
  assert.equal(body.input[0]!.namespace, "nomo");
});

test("only listed models are offered", async () => {
  const flow = await signIn("chatgpt.tokens.use.direct");
  await flow.done;
  const provider = new ChatGptProvider(flow.directory, (async () =>
    Response.json({ models: [{ slug: "a", display_name: "A", visibility: "list" }, { slug: "b", visibility: "hide" }] })) as typeof fetch);
  assert.deepEqual(await provider.models(), [{ id: "a", name: "A" }]);
});

test("a token refused before expiry is refreshed once and the call repeated", async () => {
  const flow = await signIn("chatgpt.tokens.use.direct");
  await flow.done;
  const used: string[] = [];
  const provider = new ChatGptProvider(flow.directory, (async (url: string | URL, init?: RequestInit) => {
    if (!String(url).startsWith("https://api.openai.com/")) return flow.request(url, init);
    used.push(new Headers(init?.headers).get("authorization")!);
    return used.length === 1
      ? new Response(null, { status: 401 })
      : Response.json({ models: [{ slug: "a", visibility: "list" }] });
  }) as typeof fetch);
  assert.deepEqual(await provider.models(), [{ id: "a", name: "a" }]);
  assert.deepEqual(used, ["Bearer access-1", "Bearer access-2"]);
});

test("an outage at the token endpoint does not ask for a new sign-in", async () => {
  const flow = await signIn("chatgpt.tokens.use.direct", 1);
  await flow.done;
  await assert.rejects(
    chatGptAccessToken(flow.directory, (async () => new Response(null, { status: 503 })) as typeof fetch),
    (error: Error) => /Try again shortly/.test(error.message) && !/Sign in again/.test(error.message),
  );
  await assert.rejects(
    chatGptAccessToken(flow.directory, (async () => { throw new TypeError("fetch failed"); }) as typeof fetch),
    /Could not reach ChatGPT/,
  );
});

test("a refresh token already spent by another process uses that process's result", async () => {
  const flow = await signIn("chatgpt.tokens.use.direct", 1);
  await flow.done;
  const file = join(flow.directory, "account.json");
  const account = JSON.parse(await readFile(file, "utf8"));
  const request = (async () => {
    await writeFile(file, JSON.stringify({ ...account, accessToken: "theirs", refreshToken: "rotated", expiresAt: Date.now() + 3600_000 }));
    return new Response(null, { status: 400 });
  }) as typeof fetch;
  assert.equal(await chatGptAccessToken(flow.directory, request), "theirs");
});
