import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { request as httpRequest } from "node:http";
import type { IncomingHttpHeaders } from "node:http";
import type { TestContext } from "node:test";

import {
  startLocalOAuthAuthorizationServer,
  type LocalOAuthAuthorizationServerOptions,
  type LocalOAuthAuthorizationServer,
  type LocalOAuthConsentDecision,
  type LocalOAuthConsentRequest,
} from "./local-oauth-authorization-server.ts";

export const READ = "aws.s3.bucket.delete";
export const WRITE = "aws.ec2.instance.stop";
export const UPSTREAM = "fixture-upstream";
export const REDIRECT = "http://127.0.0.1:43123/callback";
export const OTHER_RESOURCE = "http://127.0.0.1:43124/mcp";

export type Overrides = Record<string, string | undefined>;

export function opaque(): string {
  return randomBytes(32).toString("base64url");
}

export function pkce(): { verifier: string; challenge: string } {
  const verifier = opaque();
  return { verifier, challenge: createHash("sha256").update(verifier).digest("base64url") };
}

export function assertAbsent(text: string, secret: string, where: string): void {
  // Do not include either value in an assertion failure.
  assert.ok(!text.includes(secret), `credential must not appear in ${where}`);
}

export async function readBody(response: Response): Promise<Record<string, any>> {
  const text = await response.text();
  return text === "" ? {} : JSON.parse(text) as Record<string, any>;
}

export async function expectError(
  response: Response,
  status: number,
  error: string,
  label = "",
): Promise<Record<string, any>> {
  assert.equal(response.status, status, label);
  assert.equal(response.headers.get("location"), null, label);
  const body = await readBody(response);
  assert.equal(body.error, error, label);
  assert.ok(!("access_token" in body), "an error response must not issue a token");
  return body;
}

export function rawGet(
  url: string | URL,
  headers: Record<string, string>,
): Promise<{ status: number; headers: IncomingHttpHeaders; body: string }> {
  return new Promise((resolve, reject) => {
    const request = httpRequest(url, { method: "GET", headers }, (response) => {
      const chunks: Buffer[] = [];
      response.on("data", (chunk: Buffer) => chunks.push(chunk));
      response.on("error", reject);
      response.on("end", () => resolve({
        status: response.statusCode ?? 0,
        headers: response.headers,
        body: Buffer.concat(chunks).toString("utf8"),
      }));
    });
    request.on("error", reject);
    request.end();
  });
}

export function form(
  server: LocalOAuthAuthorizationServer,
  endpoint: "token" | "revoke",
  parameters: Overrides | URLSearchParams,
): Promise<Response> {
  let body: URLSearchParams;
  if (parameters instanceof URLSearchParams) {
    body = parameters;
  } else {
    body = new URLSearchParams();
    for (const [key, value] of Object.entries(parameters)) {
      if (value !== undefined) body.set(key, value);
    }
  }
  return fetch(new URL(endpoint, server.issuer), {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: body.toString(),
  });
}

export type AuthFixtureOptions = Partial<Omit<LocalOAuthAuthorizationServerOptions, "consent">> & {
  decision?: (request: LocalOAuthConsentRequest) => LocalOAuthConsentDecision;
};

export function authClient(
  as: LocalOAuthAuthorizationServer,
  resource: string,
  consentCalls: LocalOAuthConsentRequest[],
) {
  function authorizeRaw(overrides: Overrides = {}, challenge = pkce().challenge) {
    const url = new URL("authorize", as.issuer);
    const parameters: Overrides = {
      response_type: "code",
      client_id: "conformance-client",
      redirect_uri: REDIRECT,
      resource,
      scope: `${READ} ${WRITE}`,
      state: "conformance-state",
      code_challenge: challenge,
      code_challenge_method: "S256",
      ...overrides,
    };
    for (const [key, value] of Object.entries(parameters)) {
      if (value !== undefined) url.searchParams.set(key, value);
    }
    return url;
  }

  async function authorize(overrides: Overrides = {}) {
    const pair = pkce();
    const url = authorizeRaw(overrides, pair.challenge);
    const response = await fetch(url, { redirect: "manual" });
    return { response, ...pair };
  }

  async function code(overrides: Overrides = {}): Promise<Record<string, string>> {
    const issued = await authorize(overrides);
    assert.equal(issued.response.status, 302);
    await issued.response.text();
    const location = new URL(issued.response.headers.get("location") ?? "");
    const value = location.searchParams.get("code");
    assert.ok(value !== null, "authorization response must contain a code");
    return {
      grant_type: "authorization_code",
      code: value,
      redirect_uri: new URL(overrides.redirect_uri ?? REDIRECT).href,
      client_id: overrides.client_id ?? "conformance-client",
      resource: new URL(overrides.resource ?? resource).href,
      code_verifier: issued.verifier,
    };
  }

  function exchange(parameters: Overrides): Promise<Response> {
    return form(as, "token", parameters);
  }

  async function issue(overrides: Overrides = {}) {
    const parameters = await code(overrides);
    const response = await exchange(parameters);
    assert.equal(response.status, 200);
    const body = await readBody(response);
    assert.ok(typeof body.access_token === "string", "token response must contain an access token");
    return {
      token: body.access_token as string,
      body,
      code: parameters.code!,
      verifier: parameters.code_verifier!,
      parameters,
    };
  }

  return { as, resource, consentCalls, authorizeRaw, authorize, code, exchange, issue };
}

export async function startAuth(
  t: { after(fn: () => Promise<void>): unknown },
  options: AuthFixtureOptions = {},
  resource = "http://127.0.0.1:43125/mcp",
) {
  const { decision, ...rest } = options;
  const consentCalls: LocalOAuthConsentRequest[] = [];
  const as = await startLocalOAuthAuthorizationServer({
    scopesSupported: [READ, WRITE],
    allowedResources: [resource, OTHER_RESOURCE],
    upstreamId: UPSTREAM,
    ...rest,
    consent(request) {
      consentCalls.push(request);
      return decision?.(request) ?? {
        approved: true,
        identity: { agentId: "conformance-agent", toolScope: [...request.scopes] },
      };
    },
  });
  t.after(() => as.close());
  return authClient(as, resource, consentCalls);
}

export type AuthFixture = ReturnType<typeof authClient>;

/** Freeze wall-clock time without freezing network or timer behavior. */
export function freezeClock(t: TestContext): { now: () => number; set: (value: number) => void } {
  let current = 1_800_000_000_000;
  t.mock.method(Date, "now", () => current);
  return {
    now: () => current,
    set: (value: number) => { current = value; },
  };
}
