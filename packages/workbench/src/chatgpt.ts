/**
 * "Sign in with ChatGPT" for a locally run open-source tool.
 *
 * Written from OpenAI's published protocol:
 * https://developers.openai.com/siwc/token-sharing-open-source
 * A first sign-in registers this host with OpenAI, so there is no client secret
 * or API key. Tokens stay in one owner-only file in the NOMO data directory.
 */
import { createHash, createPublicKey, randomBytes, randomUUID, verify } from "node:crypto";
import { spawn } from "node:child_process";
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { defaultHarnessSettings, type HarnessSettings } from "./harness-settings.ts";
import { OpenAIResponsesAdapter } from "./provider-adapters/openai-responses.ts";
import type { ProviderClient } from "./provider-adapters/types.ts";
import { ProviderRequestError, type Model } from "./provider.ts";

const ISSUER = "https://auth.openai.com";
const AUTHORIZE_URL = `${ISSUER}/api/accounts/authorize`;
const TOKEN_URL = `${ISSUER}/api/accounts/oauth/token`;
const JWKS_URL = `${ISSUER}/.well-known/jwks.json`;
export const CHATGPT_BASE_URL = "https://api.openai.com/v1";
/** Stands in for a key in the saved provider profile. It is not a secret. */
export const CHATGPT_PLACEHOLDER_KEY = "chatgpt-oauth";
const PLAN_SCOPE = "chatgpt.tokens.use.direct";
const SCOPES = `openid profile email offline_access resource.invoke ${PLAN_SCOPE}`;
const SIGN_IN_TIMEOUT_MS = 5 * 60_000;

export type ChatGptAccount = {
  clientId: string;
  subject: string;
  accessToken: string;
  refreshToken: string;
  expiresAt: number;
};

async function save(directory: string, name: string, value: unknown): Promise<void> {
  await mkdir(directory, { recursive: true, mode: 0o700 });
  const target = join(directory, name);
  const temporary = `${target}.${process.pid}.tmp`;
  await writeFile(temporary, JSON.stringify(value), { mode: 0o600 });
  await rename(temporary, target);
}

async function load<T>(directory: string, name: string): Promise<T | undefined> {
  try {
    return JSON.parse(await readFile(join(directory, name), "utf8")) as T;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return undefined;
    throw new Error("The saved ChatGPT sign-in could not be read. Sign in again.");
  }
}

async function hostId(directory: string): Promise<string> {
  const stored = await load<{ id: string }>(directory, "host.json");
  if (stored?.id) return stored.id;
  const id = `urn:uuid:${randomUUID()}`;
  await save(directory, "host.json", { id });
  return id;
}

type TokenReply = {
  access_token?: unknown;
  refresh_token?: unknown;
  id_token?: unknown;
  expires_in?: unknown;
  scope?: unknown;
};

async function tokenRequest(request: typeof fetch, form: Record<string, string>): Promise<TokenReply> {
  let response: Response;
  try {
    response = await request(TOKEN_URL, {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: new URLSearchParams(form).toString(),
      redirect: "error",
      signal: AbortSignal.timeout(20_000),
    });
  } catch {
    throw new Error("Could not reach ChatGPT sign-in. Check your connection and try again.");
  }
  if (!response.ok) {
    await response.body?.cancel().catch(() => {});
    // An outage or rate limit keeps the saved sign-in; only a refusal asks for a new one.
    if (response.status === 429 || response.status >= 500)
      throw new Error(`ChatGPT sign-in is unavailable right now (HTTP ${response.status}). Try again shortly.`);
    throw new Error(`ChatGPT sign-in was refused (HTTP ${response.status}). Sign in again with /connect chatgpt.`);
  }
  try {
    return (await response.json()) as TokenReply;
  } catch {
    throw new Error("ChatGPT sign-in returned an unreadable reply. Try again.");
  }
}

/** Signature, issuer, audience, expiry and nonce, all before anything is kept. */
export async function verifyIdToken(
  token: string,
  expected: { clientId: string; nonce: string },
  request: typeof fetch,
  now = Date.now(),
): Promise<string> {
  const [head, payload, signature] = token.split(".");
  const fail = () => new Error("ChatGPT returned an identity token that did not check out.");
  if (!head || !payload || !signature) throw fail();
  const header = JSON.parse(Buffer.from(head, "base64url").toString()) as { alg?: string; kid?: string };
  const claims = JSON.parse(Buffer.from(payload, "base64url").toString()) as {
    iss?: string; aud?: string | string[]; exp?: number; nonce?: string; sub?: string;
  };
  if (header.alg !== "RS256") throw fail();
  const response = await request(JWKS_URL, { signal: AbortSignal.timeout(20_000) });
  const keys = ((await response.json()) as { keys?: Array<Record<string, unknown>> }).keys ?? [];
  const jwk = keys.find((key) => key.kid === header.kid);
  if (!jwk) throw fail();
  const signed = verify(
    "RSA-SHA256",
    Buffer.from(`${head}.${payload}`),
    createPublicKey({ key: jwk, format: "jwk" }),
    Buffer.from(signature, "base64url"),
  );
  const audiences = Array.isArray(claims.aud) ? claims.aud : [claims.aud];
  if (
    !signed ||
    claims.iss !== ISSUER ||
    !audiences.includes(expected.clientId) ||
    claims.nonce !== expected.nonce ||
    typeof claims.exp !== "number" ||
    claims.exp * 1000 <= now ||
    !claims.sub
  )
    throw fail();
  return claims.sub;
}

function openBrowser(url: string): void {
  const [command, args] =
    process.platform === "darwin" ? ["open", [url]]
    : process.platform === "win32" ? ["rundll32", ["url.dll,FileProtocolHandler", url]]
    : ["xdg-open", [url]];
  try {
    const child = spawn(command as string, args as string[], { detached: true, stdio: "ignore" });
    child.on("error", () => {});
    child.unref();
  } catch {
    // The URL is shown to the operator, so a missing opener is not a failure.
  }
}

/** Run the browser sign-in and store the account. `onUrl` shows the link. */
export async function signInWithChatGpt(
  directory: string,
  onUrl: (url: string) => void,
  options: { request?: typeof fetch; open?: (url: string) => void } = {},
): Promise<void> {
  const request = options.request ?? fetch;
  const state = randomBytes(24).toString("base64url");
  const nonce = randomBytes(24).toString("base64url");
  const verifier = randomBytes(48).toString("base64url");
  const server = createServer();
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const address = server.address();
  if (!address || typeof address === "string") throw new Error("Could not open a local sign-in port.");
  const redirectUri = `http://127.0.0.1:${address.port}/auth/callback`;
  let timer: NodeJS.Timeout | undefined;
  try {
    const callback = new Promise<URLSearchParams>((resolve, reject) => {
      timer = setTimeout(() => reject(new Error("ChatGPT sign-in timed out after five minutes.")), SIGN_IN_TIMEOUT_MS);
      server.on("request", (incoming, reply) => {
        const url = new URL(incoming.url ?? "/", redirectUri);
        // Anything that does not carry this attempt's state is ignored.
        if (url.pathname !== "/auth/callback" || url.searchParams.get("state") !== state) {
          reply.writeHead(404).end();
          return;
        }
        reply.writeHead(200, { "content-type": "text/plain; charset=utf-8", connection: "close" });
        reply.end("You can close this tab and return to NOMO.");
        resolve(url.searchParams);
      });
    });
    const url = new URL(AUTHORIZE_URL);
    url.search = new URLSearchParams({
      client_id: "dynamic_agent_client",
      agent_name_hint: "NOMO",
      ext_agent_host_id: await hostId(directory),
      response_type: "code",
      redirect_uri: redirectUri,
      scope: SCOPES,
      resource: CHATGPT_BASE_URL,
      state,
      nonce,
      code_challenge_method: "S256",
      code_challenge: createHash("sha256").update(verifier).digest("base64url"),
    }).toString();
    onUrl(url.toString());
    (options.open ?? openBrowser)(url.toString());
    const answer = await callback;
    if (answer.get("error")) throw new Error("ChatGPT sign-in was declined.");
    const code = answer.get("code");
    const clientId = answer.get("client_id");
    if (!code || !clientId || clientId === "dynamic_agent_client")
      throw new Error("ChatGPT did not finish registering NOMO. Try again.");
    const tokens = await tokenRequest(request, {
      grant_type: "authorization_code",
      client_id: clientId,
      code,
      code_verifier: verifier,
      redirect_uri: redirectUri,
      resource: CHATGPT_BASE_URL,
    });
    if (typeof tokens.id_token !== "string" || typeof tokens.access_token !== "string" || typeof tokens.refresh_token !== "string")
      throw new Error("ChatGPT sign-in returned no usable tokens.");
    const subject = await verifyIdToken(tokens.id_token, { clientId, nonce }, request);
    if (typeof tokens.scope !== "string" || !tokens.scope.split(" ").includes(PLAN_SCOPE))
      throw new Error("Signed in, but ChatGPT plan usage was not allowed. It needs a Plus or Pro plan and your approval.");
    await save(directory, "account.json", {
      clientId,
      subject,
      accessToken: tokens.access_token,
      refreshToken: tokens.refresh_token,
      expiresAt: Date.now() + (typeof tokens.expires_in === "number" ? tokens.expires_in : 3600) * 1000,
    } satisfies ChatGptAccount);
  } finally {
    if (timer) clearTimeout(timer);
    server.close();
    server.closeAllConnections();
  }
}

const refreshes = new Map<string, Promise<string>>();

const fresh = (account: ChatGptAccount) => account.expiresAt - Date.now() > 60_000;

/**
 * A live access token. Refreshes are serialized because the token rotates.
 * `rejected` is a token the API refused before its expiry, so it is replaced.
 */
export function chatGptAccessToken(
  directory: string,
  request: typeof fetch = fetch,
  rejected?: string,
): Promise<string> {
  const pending = refreshes.get(directory);
  if (pending) return pending;
  const next = (async () => {
    const account = await load<ChatGptAccount>(directory, "account.json");
    if (!account) throw new Error("No ChatGPT account is signed in. Use /connect chatgpt.");
    if (fresh(account) && account.accessToken !== rejected) return account.accessToken;
    let tokens: TokenReply;
    try {
      tokens = await tokenRequest(request, {
        grant_type: "refresh_token",
        client_id: account.clientId,
        refresh_token: account.refreshToken,
        resource: CHATGPT_BASE_URL,
      });
    } catch (error) {
      // A second NOMO on this machine may have spent the refresh token first.
      const other = await load<ChatGptAccount>(directory, "account.json");
      if (other && other.refreshToken !== account.refreshToken && fresh(other)) return other.accessToken;
      throw error;
    }
    if (typeof tokens.access_token !== "string") throw new Error("ChatGPT sign-in expired. Use /connect chatgpt.");
    await save(directory, "account.json", {
      ...account,
      accessToken: tokens.access_token,
      refreshToken: typeof tokens.refresh_token === "string" ? tokens.refresh_token : account.refreshToken,
      expiresAt: Date.now() + (typeof tokens.expires_in === "number" ? tokens.expires_in : 3600) * 1000,
    } satisfies ChatGptAccount);
    return tokens.access_token;
  })().finally(() => refreshes.delete(directory));
  refreshes.set(directory, next);
  return next;
}

/**
 * The plan-usage route is the public Responses API with extra rules: always
 * stored off and streamed, no output token cap, and function tools inside a
 * namespace.
 */
export function planUsageBody(body: Record<string, unknown>): Record<string, unknown> {
  const { max_output_tokens: _cap, tools, input, ...rest } = body;
  return {
    ...rest,
    input: (input as Array<Record<string, unknown>>).map((item) =>
      item.type === "function_call" ? { ...item, namespace: "nomo" } : item,
    ),
    ...(Array.isArray(tools) && tools.length
      ? { tools: [{ type: "namespace", name: "nomo", description: "Tools governed by NOMO.", tools }] }
      : {}),
    store: false,
    stream: true,
  };
}

export class ChatGptProvider implements ProviderClient {
  private readonly directory: string;
  private readonly request: typeof fetch;
  private readonly settings: Partial<HarnessSettings> | (() => HarnessSettings);
  private seen: string | undefined;

  constructor(
    directory: string,
    request: typeof fetch = fetch,
    settings: Partial<HarnessSettings> | (() => HarnessSettings) = () => defaultHarnessSettings(),
  ) {
    this.directory = directory;
    this.request = request;
    this.settings = settings;
  }

  /** Run once, and once more with a new token if this one was refused. */
  private async authorized<T>(run: (token: string) => Promise<T>, refused: (value: unknown) => boolean): Promise<T> {
    const token = await chatGptAccessToken(this.directory, this.request);
    this.seen = token;
    try {
      const result = await run(token);
      if (!refused(result)) return result;
    } catch (error) {
      if (!refused(error)) throw error;
    }
    this.seen = await chatGptAccessToken(this.directory, this.request, token);
    return run(this.seen);
  }

  async models(): Promise<readonly Model[]> {
    const response = await this.authorized(
      (token) =>
        this.request(`${CHATGPT_BASE_URL}/models`, {
          headers: { authorization: `Bearer ${token}` },
          redirect: "error",
          signal: AbortSignal.timeout(15_000),
        }),
      (value) => value instanceof Response && value.status === 401,
    );
    if (!response.ok) throw new Error(`ChatGPT model list failed (HTTP ${response.status}).`);
    const body = (await response.json()) as {
      models?: Array<{ slug?: unknown; display_name?: unknown; visibility?: unknown }>;
    };
    return (body.models ?? []).flatMap((model) =>
      typeof model.slug === "string" && model.visibility === "list"
        ? [{ id: model.slug, name: typeof model.display_name === "string" ? model.display_name : model.slug }]
        : [],
    );
  }

  async complete(...args: Parameters<ProviderClient["complete"]>): ReturnType<ProviderClient["complete"]> {
    const [model, messages, tools, signal, onDelta, onReasoning, options] = args;
    const send = (token: string) => new OpenAIResponsesAdapter(
      {
        providerId: "openai",
        transport: "openai-responses",
        baseUrl: CHATGPT_BASE_URL,
        auth: { kind: "api-key", apiKey: token },
        model,
      },
      (url, init) =>
        this.request(url, { ...init, body: JSON.stringify(planUsageBody(JSON.parse(String(init?.body)))) }),
      this.settings,
    // The route only streams, so a caller with no listener still gets one.
    ).complete(model, messages, tools, signal, onDelta ?? (() => {}), onReasoning, options);
    // A 401 arrives before any text, so nothing is shown twice.
    return this.authorized(send, (value) => value instanceof ProviderRequestError && value.status === 401);
  }

  redact(text: string): string {
    return this.seen ? text.split(this.seen).join("[redacted]") : text;
  }
}
