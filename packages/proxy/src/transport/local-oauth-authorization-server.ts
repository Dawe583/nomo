/**
 * Loopback OAuth 2.1 authorization server for the local NOMO MCP endpoint.
 *
 * Scope of this module: a disposable, in-memory, single-process authorization
 * server that speaks the authorization-code + PKCE (S256) profile a local MCP
 * client needs to reach {@link startLocalMcpHttpServer}. It is deliberately
 * small:
 *
 *  - RFC 8414 metadata at `/.well-known/oauth-authorization-server`.
 *  - `GET /authorize`: full parameter validation, then a host-supplied consent
 *    callback, then a short-lived one-time authorization code bound to the
 *    client, redirect URI, resource, scopes, PKCE challenge and the approved
 *    agent identity.
 *  - `POST /token`: `application/x-www-form-urlencoded` only, S256 verifier
 *    check against the stored challenge, strict binding checks, one-time code
 *    consumption, then an opaque 43-character bearer access token.
 *  - `POST /revoke`: RFC 7009 token revocation, form-encoded only. Known
 *    access tokens are removed immediately; unknown, expired and already
 *    revoked tokens receive the same empty 200 response so token validity is
 *    never disclosed. Revocation is idempotent and never resurrects a token.
 *
 * Not provided: dynamic client registration, refresh tokens, introspection,
 * a persistent client or token registry, or multi-process state. Everything
 * lives in process memory and disappears on `close()`.
 */
import { createHash, randomBytes, timingSafeEqual } from "node:crypto";
import { createServer } from "node:http";
import type { IncomingMessage, Server, ServerResponse } from "node:http";
import { localhostHostValidation, localhostOriginValidation } from "@modelcontextprotocol/node";

import type { LocalGrantIdentity } from "./http-server.ts";
import {
  createInMemoryLocalOAuthClientStore,
  isSafeLocalOAuthRedirectUri,
  validateLocalOAuthClient,
  type LocalOAuthClient,
  type LocalOAuthClientMode,
  type LocalOAuthClientStore,
} from "../oauth/clients.ts";

/** Facts the host sees before it decides whether to approve a grant. */
export type LocalOAuthConsentRequest = Readonly<{
  clientId: string;
  redirectUri: string;
  resource: string;
  scopes: readonly string[];
}>;

/** Identity the host binds to the authorization code after consent. */
export type LocalOAuthApprovedIdentity = Readonly<{
  agentId: string;
  toolScope: readonly string[];
}>;

export type LocalOAuthConsentDecision =
  | Readonly<{ approved: true; identity: LocalOAuthApprovedIdentity }>
  | Readonly<{
      approved: false;
      error?: "access_denied" | "invalid_scope";
      errorDescription?: string;
    }>;

export type LocalOAuthAuthorizationServerOptions = Readonly<{
  /** Port to bind on 127.0.0.1. Defaults to 0 (an ephemeral port). */
  port?: number;
  /** Scope tokens this authorization server understands and may issue. */
  scopesSupported: readonly string[];
  /** Exact resource identifiers a client may request. */
  allowedResources: readonly string[];
  /** Host trust decision. Called once per `/authorize` request. */
  consent: (
    request: LocalOAuthConsentRequest,
  ) => LocalOAuthConsentDecision | Promise<LocalOAuthConsentDecision>;
  /** When set, grants resolve only for this local MCP upstream id. */
  upstreamId?: string;
  /** Lifetime of an issued authorization code. Default 60s, max 10 min. */
  authorizationCodeTtlMs?: number;
  /** Lifetime of an issued access token. Default 60s, max 1 hour. */
  accessTokenTtlSeconds?: number;
  /**
   * "registered" enforces registered clients and exact redirect URIs.
   * Supplying clients or clientStore selects registered mode.
   * "legacy" preserves the transitional behavior in which any well-formed
   * client reaches host consent. When nothing is supplied, legacy mode remains
   * the default for compatibility with existing callers.
   */
  clientMode?: LocalOAuthClientMode;
  /** Initial public clients, held in a new in-memory store. */
  clients?: readonly LocalOAuthClient[];
  /** Host-provided client store. The caller retains ownership of the store. */
  clientStore?: LocalOAuthClientStore;
}>;

export type LocalOAuthAuthorizationServer = Readonly<{
  /** RFC 8414 issuer, also the `iss` value returned on authorization responses. */
  issuer: string;
  close: () => Promise<void>;
  /** Matches {@link LocalMcpHttpServerOptions.resolveGrant}. */
  resolveGrant: (token: string, upstreamId: string) => LocalGrantIdentity | null;
  /** Matches {@link LocalMcpHttpServerOptions.validateGrant}. */
  validateGrant: (token: string, upstreamId: string, toolName: string) => LocalGrantIdentity | null;
}>;

const MAX_SCOPE_COUNT = 64;
const MAX_SCOPE_TOKEN_LENGTH = 64;
const SCOPE_TOKEN = /^[\x21\x23-\x5b\x5d-\x7e]{1,64}$/;
const MAX_IDENTIFIER_LENGTH = 160;
const MAX_CLIENT_ID_LENGTH = 256;
const MAX_REDIRECT_URI_LENGTH = 2048;
const MAX_STATE_LENGTH = 512;
const MAX_ALLOWED_RESOURCES = 64;
const MAX_FORM_BODY_BYTES = 8 * 1024;
const MAX_REQUEST_TARGET_LENGTH = 8 * 1024;
const MAX_PENDING_AUTHORIZATION_CODES = 256;
const MAX_OUTSTANDING_ACCESS_TOKENS = 1024;
const PKCE_CHALLENGE = /^[A-Za-z0-9_-]{43}$/;
const PKCE_VERIFIER = /^[A-Za-z0-9._~-]{43,128}$/;
const AUTHORIZATION_CODE_TTL_MAX_MS = 10 * 60 * 1000;
const ACCESS_TOKEN_TTL_MAX_SECONDS = 60 * 60;

type AuthorizationCodeRecord = {
  clientId: string;
  redirectUri: string;
  resource: string;
  scopes: readonly string[];
  codeChallenge: string;
  agentId: string;
  toolScope: readonly string[];
  expiresAt: number;
};

type AccessTokenRecord = {
  clientId: string;
  agentId: string;
  toolScope: readonly string[];
  resource: string;
  expiresAt: number;
};

const validateHost = localhostHostValidation();
const validateOrigin = localhostOriginValidation();

/**
 * Starts the loopback authorization server. Every issued grant is an opaque
 * random bearer token held only in this process; nothing is written to disk
 * and nothing is logged.
 */
export async function startLocalOAuthAuthorizationServer(
  options: LocalOAuthAuthorizationServerOptions,
): Promise<LocalOAuthAuthorizationServer> {
  if (typeof options !== "object" || options === null)
    throw new TypeError("Local OAuth authorization server options are required");
  const port = options.port ?? 0;
  if (!Number.isSafeInteger(port) || port < 0 || port > 65535)
    throw new RangeError("Local OAuth port must be between 0 and 65535");
  const scopesSupported = boundedScopeList(options.scopesSupported, "scopesSupported");
  const allowedResources = boundedResourceList(options.allowedResources, "allowedResources");
  const upstreamId = options.upstreamId === undefined
    ? null
    : identifier(options.upstreamId, "upstreamId");
  const consent = options.consent;
  if (typeof consent !== "function")
    throw new TypeError("Local OAuth consent must be a function");
  const authorizationCodeTtlMs = boundedInteger(
    options.authorizationCodeTtlMs ?? 60_000,
    "authorizationCodeTtlMs",
    1_000,
    AUTHORIZATION_CODE_TTL_MAX_MS,
  );
  const accessTokenTtlSeconds = boundedInteger(
    options.accessTokenTtlSeconds ?? 60,
    "accessTokenTtlSeconds",
    1,
    ACCESS_TOKEN_TTL_MAX_SECONDS,
  );

  const codes = new Map<string, AuthorizationCodeRecord>();
  const tokens = new Map<string, AccessTokenRecord>();

  const clientMode = options.clientMode ??
    (options.clients !== undefined || options.clientStore !== undefined ? "registered" : "legacy");
  if (clientMode !== "registered" && clientMode !== "legacy")
    throw new TypeError("Local OAuth clientMode must be registered or legacy");
  if (options.clients !== undefined && options.clientStore !== undefined)
    throw new TypeError("Local OAuth accepts either clients or clientStore, not both");
  if (clientMode === "legacy" && (options.clients !== undefined || options.clientStore !== undefined))
    throw new TypeError("Local OAuth legacy client mode cannot be combined with registered clients");

  let clientStore: LocalOAuthClientStore | null = null;
  if (clientMode === "registered") {
    if (options.clientStore !== undefined) {
      const supplied = options.clientStore;
      if (typeof supplied !== "object" || supplied === null ||
          typeof supplied.get !== "function" ||
          typeof supplied.register !== "function" ||
          typeof supplied.delete !== "function")
        throw new TypeError("Local OAuth clientStore must implement get, register and delete");
      clientStore = supplied;
    } else {
      clientStore = createInMemoryLocalOAuthClientStore(options.clients === undefined ? [] : options.clients);
    }
  }

  function registeredClient(clientId: string): LocalOAuthClient | undefined {
    if (clientStore === null) throw new Error("client registry is unavailable");
    try {
      const found = clientStore.get(clientId);
      if (found === undefined) return undefined;
      const client = validateLocalOAuthClient(found);
      if (client.clientId !== clientId) throw new TypeError("mismatched client record");
      return client;
    } catch {
      throw new Error("client registry is unavailable");
    }
  }

  function clientAllowsRedirect(clientId: string, redirectUri: string): boolean {
    const client = registeredClient(clientId);
    return client !== undefined &&
      isSafeLocalOAuthRedirectUri(redirectUri) &&
      client.redirectUris.includes(redirectUri);
  }

  const server = createServer((request, response) => {
    void handleHttpRequest(request, response).catch(() => {
      if (!response.headersSent)
        writeJson(response, 500, {
          error: "server_error",
          error_description: "internal authorization server failure",
        });
      else response.destroy();
    });
  });

  try {
    await listenLoopback(server, port);
  } catch (error) {
    await closeNodeServer(server);
    throw error;
  }

  const address = server.address();
  if (!address || typeof address === "string") {
    await closeNodeServer(server);
    throw new Error("Local OAuth listener has no TCP address");
  }
  // Canonical issuer form: `new URL(origin).href`, which carries a trailing
  // slash. The Resource Server advertises `authorization_servers` through the
  // SDK's URL normalization, so matching forms keep discovery consistent.
  const issuer = new URL(`http://127.0.0.1:${address.port}`).href;
  const authorizationEndpoint = new URL("authorize", issuer).href;
  const tokenEndpoint = new URL("token", issuer).href;
  const revocationEndpoint = new URL("revoke", issuer).href;
  const metadata = Object.freeze({
    issuer,
    authorization_endpoint: authorizationEndpoint,
    token_endpoint: tokenEndpoint,
    revocation_endpoint: revocationEndpoint,
    response_types_supported: ["code"],
    grant_types_supported: ["authorization_code"],
    code_challenge_methods_supported: ["S256"],
    token_endpoint_auth_methods_supported: ["none"],
    scopes_supported: [...scopesSupported],
    authorization_response_iss_parameter_supported: true,
  });

  let closePromise: Promise<void> | null = null;
  return Object.freeze({
    issuer,
    close() {
      closePromise ??= closeNodeServer(server).then(() => {
        codes.clear();
        tokens.clear();
      });
      return closePromise;
    },
    resolveGrant,
    validateGrant,
  });

  function resolveGrant(
    token: string,
    requestedUpstreamId: string,
  ): LocalGrantIdentity | null {
    if (typeof token !== "string" || token.length === 0) return null;
    if (upstreamId !== null && requestedUpstreamId !== upstreamId) return null;
    const record = tokens.get(token);
    if (record === undefined) return null;
    if (record.expiresAt <= Date.now()) {
      tokens.delete(token);
      return null;
    }
    if (clientStore !== null) {
      try {
        if (registeredClient(record.clientId) === undefined) {
          tokens.delete(token);
          return null;
        }
      } catch {
        return null;
      }
    }
    return Object.freeze({
      agentId: record.agentId,
      ...(clientStore === null ? {} : { clientId: record.clientId }),
      toolScope: Object.freeze([...record.toolScope]),
      expiresAt: record.expiresAt,
      resource: record.resource,
    });
  }

  function validateGrant(
    token: string,
    requestedUpstreamId: string,
    toolName: string,
  ): LocalGrantIdentity | null {
    if (typeof toolName !== "string" || toolName.length === 0) return null;
    const identity = resolveGrant(token, requestedUpstreamId);
    if (identity === null) return null;
    return identity.toolScope.includes(toolName) ? identity : null;
  }

  async function handleHttpRequest(
    request: IncomingMessage,
    response: ServerResponse,
  ): Promise<void> {
    if (!validateHost(request, response) || !validateOrigin(request, response))
      return;
    const rawTarget = request.url ?? "/";
    if (rawTarget.length > MAX_REQUEST_TARGET_LENGTH) {
      writeJson(response, 414, { error: "invalid_request" });
      return;
    }
    // Origin-form only: an absolute-form or scheme-relative target must not be
    // able to select a route on another authority.
    if (!rawTarget.startsWith("/") || rawTarget.startsWith("//")) {
      writeJson(response, 400, { error: "invalid_request" });
      return;
    }
    let pathname: string;
    let query: URLSearchParams;
    try {
      const target = new URL(rawTarget, issuer);
      pathname = target.pathname;
      query = target.searchParams;
    } catch {
      writeJson(response, 400, { error: "invalid_request" });
      return;
    }

    if (pathname === "/.well-known/oauth-authorization-server") {
      if (request.method !== "GET") {
        response.writeHead(405, { allow: "GET", "content-type": "application/json" });
        response.end(JSON.stringify({ error: "invalid_request" }));
        return;
      }
      response.writeHead(200, {
        "content-type": "application/json",
        "cache-control": "no-store",
      });
      response.end(JSON.stringify(metadata));
      return;
    }

    if (pathname === "/authorize") {
      if (request.method !== "GET") {
        response.writeHead(405, { allow: "GET", "content-type": "application/json" });
        response.end(JSON.stringify({ error: "invalid_request" }));
        return;
      }
      await handleAuthorize(query, response);
      return;
    }

    if (pathname === "/revoke") {
      if (request.method !== "POST") {
        response.writeHead(405, {
          allow: "POST",
          "content-type": "application/json",
          "cache-control": "no-store",
        });
        response.end(JSON.stringify({ error: "invalid_request" }));
        return;
      }
      await handleRevoke(request, response);
      return;
    }

    if (pathname === "/token") {
      if (request.method !== "POST") {
        response.writeHead(405, { allow: "POST", "content-type": "application/json" });
        response.end(JSON.stringify({ error: "invalid_request" }));
        return;
      }
      await handleToken(request, response);
      return;
    }

    writeJson(response, 404, { error: "invalid_request" });
  }

  async function handleAuthorize(
    query: URLSearchParams,
    response: ServerResponse,
  ): Promise<void> {
    const responseType = single(query, "response_type");
    const clientId = single(query, "client_id");
    const redirectUri = single(query, "redirect_uri");
    const resource = single(query, "resource");
    const scope = single(query, "scope");
    const state = single(query, "state");
    const codeChallenge = single(query, "code_challenge");
    const codeChallengeMethod = single(query, "code_challenge_method");

    // Every failure below is answered with JSON instead of a redirect. Without
    // a client registry this server cannot attribute an error to a validated
    // client, and redirecting an unvalidated `redirect_uri` would be an open
    // redirect. Only an explicit, host-supplied consent decision redirects.
    if (
      responseType === null || clientId === null || redirectUri === null ||
      resource === null || scope === null || codeChallenge === null ||
      codeChallengeMethod === null || state === null
    ) {
      authorizeError(response, 400, "invalid_request", "a parameter was repeated");
      return;
    }
    if (responseType !== "code") {
      authorizeError(response, 400, "unsupported_response_type", "response_type must be code");
      return;
    }
    if (clientId === undefined || !isClientId(clientId)) {
      authorizeError(response, 400, "invalid_request", "client_id is required and must be well-formed");
      return;
    }
    if (redirectUri === undefined || validateRedirectUri(redirectUri) === null) {
      authorizeError(
        response,
        400,
        "invalid_request",
        "redirect_uri must be an absolute http(s) URL without credentials or fragment",
      );
      return;
    }
    if (redirectUri.length > MAX_REDIRECT_URI_LENGTH) {
      authorizeError(response, 400, "invalid_request", "redirect_uri is too long");
      return;
    }
    if (clientStore !== null) {
      let allowed: boolean;
      try {
        allowed = clientAllowsRedirect(clientId, redirectUri);
      } catch {
        authorizeError(response, 503, "temporarily_unavailable", "client registry is unavailable");
        return;
      }
      if (!allowed) {
        authorizeError(
          response,
          400,
          "invalid_request",
          "client_id is not registered for this redirect_uri",
        );
        return;
      }
    }
    if (state !== undefined && !isValidState(state)) {
      authorizeError(response, 400, "invalid_request", "state is malformed");
      return;
    }
    if (codeChallengeMethod !== "S256") {
      authorizeError(
        response,
        400,
        "invalid_request",
        "code_challenge_method must be S256 (PKCE is required)",
      );
      return;
    }
    if (codeChallenge === undefined || !PKCE_CHALLENGE.test(codeChallenge)) {
      authorizeError(
        response,
        400,
        "invalid_request",
        "code_challenge must be a base64url SHA-256 digest of 43 characters",
      );
      return;
    }
    const normalizedResource = resource === undefined ? null : canonicalResource(resource);
    if (normalizedResource === null || !allowedResources.includes(normalizedResource)) {
      authorizeError(
        response,
        400,
        "invalid_target",
        "resource is not a configured resource identifier for this authorization server",
      );
      return;
    }
    const requestedScopes = scope === undefined ? null : parseScopeList(scope);
    if (
      requestedScopes === null || requestedScopes.length === 0 ||
      requestedScopes.some((entry) => !scopesSupported.includes(entry))
    ) {
      authorizeError(
        response,
        400,
        "invalid_scope",
        "scope must be a non-empty subset of the scopes this server supports",
      );
      return;
    }

    const validatedRedirectUri = validateRedirectUri(redirectUri);
    if (validatedRedirectUri === null) {
      authorizeError(response, 400, "invalid_request", "redirect_uri is malformed");
      return;
    }

    const boundRedirectUri = clientStore === null ? validatedRedirectUri : redirectUri;
    let decision: LocalOAuthConsentDecision;
    try {
      decision = await consent(Object.freeze({
        clientId,
        redirectUri: boundRedirectUri,
        resource: normalizedResource,
        scopes: Object.freeze([...requestedScopes]),
      }));
    } catch {
      authorizeError(
        response,
        500,
        "server_error",
        "the consent handler failed before deciding",
      );
      return;
    }
    if (clientStore !== null) {
      // The registration may have changed while the host was deciding.
      let allowed: boolean;
      try {
        allowed = clientAllowsRedirect(clientId, redirectUri);
      } catch {
        authorizeError(response, 503, "temporarily_unavailable", "client registry is unavailable");
        return;
      }
      if (!allowed) {
        authorizeError(response, 400, "invalid_request", "client_id is not registered for this redirect_uri");
        return;
      }
    }
    if (typeof decision !== "object" || decision === null) {
      authorizeError(response, 500, "server_error", "the consent handler returned no decision");
      return;
    }
    if (decision.approved !== true) {
      const denial = decision as Extract<LocalOAuthConsentDecision, { approved: false }>;
      const error = denial.error === "invalid_scope" ? "invalid_scope" : "access_denied";
      const description = typeof denial.errorDescription === "string" &&
          denial.errorDescription.length <= 256
        ? denial.errorDescription
        : error === "access_denied"
          ? "the resource owner denied the request"
          : "the resource owner rejected the requested scope";
      redirectAuthorizationResponse(
        response,
        boundRedirectUri,
        { error, error_description: description },
        state,
      );
      return;
    }
    const approvedIdentity = validateApprovedIdentity(
      decision.identity,
      requestedScopes,
    );
    if (approvedIdentity === null) {
      authorizeError(
        response,
        500,
        "server_error",
        "the consent handler approved a malformed or over-broad identity",
      );
      return;
    }

    pruneAuthorizationCodes();
    pruneAccessTokens();
    if (codes.size >= MAX_PENDING_AUTHORIZATION_CODES) {
      authorizeError(
        response,
        503,
        "temporarily_unavailable",
        "too many pending authorization codes; retry after outstanding codes expire",
      );
      return;
    }
    const code = issueOpaqueToken();
    codes.set(code, {
      clientId,
      redirectUri: boundRedirectUri,
      resource: normalizedResource,
      scopes: Object.freeze([...requestedScopes]),
      codeChallenge,
      agentId: approvedIdentity.agentId,
      toolScope: approvedIdentity.toolScope,
      expiresAt: Date.now() + authorizationCodeTtlMs,
    });
    redirectAuthorizationResponse(response, boundRedirectUri, { code }, state);
  }

  async function handleToken(
    request: IncomingMessage,
    response: ServerResponse,
  ): Promise<void> {
    const contentType = request.headers["content-type"];
    if (typeof contentType !== "string" || !isFormUrlEncoded(contentType)) {
      writeTokenError(
        response,
        400,
        "invalid_request",
        "content-type must be application/x-www-form-urlencoded",
      );
      return;
    }
    const body = await readBoundedBody(request, MAX_FORM_BODY_BYTES);
    if (body === "too-large") {
      writeTokenError(response, 413, "invalid_request", "request body is too large");
      return;
    }
    if (body === "error") {
      writeTokenError(response, 400, "invalid_request", "request body could not be read");
      return;
    }
    let form: URLSearchParams;
    try {
      form = new URLSearchParams(body);
    } catch {
      writeTokenError(response, 400, "invalid_request", "request body is not form-encoded");
      return;
    }
    const grantType = single(form, "grant_type");
    const code = single(form, "code");
    const redirectUri = single(form, "redirect_uri");
    const clientId = single(form, "client_id");
    const resource = single(form, "resource");
    const codeVerifier = single(form, "code_verifier");
    if (
      grantType === null || code === null || redirectUri === null ||
      clientId === null || resource === null || codeVerifier === null
    ) {
      writeTokenError(response, 400, "invalid_request", "a parameter was repeated");
      return;
    }
    if (grantType !== "authorization_code") {
      writeTokenError(
        response,
        400,
        "unsupported_grant_type",
        "grant_type must be authorization_code",
      );
      return;
    }
    if (
      code === undefined || redirectUri === undefined || clientId === undefined ||
      resource === undefined || codeVerifier === undefined
    ) {
      writeTokenError(
        response,
        400,
        "invalid_request",
        "code, redirect_uri, client_id, resource and code_verifier are required",
      );
      return;
    }
    if (!PKCE_VERIFIER.test(codeVerifier)) {
      // Still consume a matching code so a malformed verifier cannot be used
      // to probe a challenge.
      consumeCode(code);
      writeTokenError(response, 400, "invalid_grant", "authorization code is invalid");
      return;
    }
    // The code is single-use regardless of whether the remaining checks pass:
    // consuming first makes replay and verifier-probing both fail closed.
    const record = consumeCode(code);
    if (record === null) {
      writeTokenError(response, 400, "invalid_grant", "authorization code is invalid");
      return;
    }
    if (record.expiresAt <= Date.now()) {
      writeTokenError(response, 400, "invalid_grant", "authorization code has expired");
      return;
    }
    if (
      !constantTimeEquals(record.clientId, clientId) ||
      !constantTimeEquals(record.redirectUri, redirectUri) ||
      !constantTimeEquals(record.resource, canonicalResource(resource) ?? resource)
    ) {
      writeTokenError(
        response,
        400,
        "invalid_grant",
        "authorization code is not bound to this client, redirect_uri or resource",
      );
      return;
    }
    if (clientStore !== null) {
      let allowed: boolean;
      try {
        allowed = clientAllowsRedirect(record.clientId, redirectUri);
      } catch {
        writeTokenError(response, 503, "temporarily_unavailable", "client registry is unavailable");
        return;
      }
      if (!allowed) {
        writeTokenError(response, 400, "invalid_grant", "authorization code is invalid");
        return;
      }
    }
    const derivedChallenge = createHash("sha256")
      .update(codeVerifier, "utf8")
      .digest("base64url");
    if (!constantTimeEquals(record.codeChallenge, derivedChallenge)) {
      writeTokenError(response, 400, "invalid_grant", "code_verifier does not match code_challenge");
      return;
    }

    pruneAccessTokens();
    if (tokens.size >= MAX_OUTSTANDING_ACCESS_TOKENS) {
      writeTokenError(
        response,
        503,
        "temporarily_unavailable",
        "too many outstanding access tokens; retry after one expires",
      );
      return;
    }
    const accessToken = issueOpaqueToken();
    tokens.set(accessToken, {
      clientId: record.clientId,
      agentId: record.agentId,
      toolScope: record.toolScope,
      resource: record.resource,
      expiresAt: Date.now() + accessTokenTtlSeconds * 1000,
    });
    response.writeHead(200, {
      "content-type": "application/json",
      "cache-control": "no-store",
      pragma: "no-cache",
    });
    response.end(JSON.stringify({
      access_token: accessToken,
      token_type: "Bearer",
      expires_in: accessTokenTtlSeconds,
      scope: record.scopes.join(" "),
    }));
  }

  async function handleRevoke(
    request: IncomingMessage,
    response: ServerResponse,
  ): Promise<void> {
    const contentType = request.headers["content-type"];
    if (typeof contentType !== "string" || !isFormUrlEncoded(contentType)) {
      writeTokenError(
        response,
        400,
        "invalid_request",
        "content-type must be application/x-www-form-urlencoded",
      );
      return;
    }
    const body = await readBoundedBody(request, MAX_FORM_BODY_BYTES);
    if (body === "too-large") {
      writeTokenError(response, 413, "invalid_request", "request body is too large");
      return;
    }
    if (body === "error") {
      writeTokenError(response, 400, "invalid_request", "request body could not be read");
      return;
    }
    const form = new URLSearchParams(body);
    for (const name of new Set(form.keys())) {
      if (form.getAll(name).length !== 1) {
        writeTokenError(response, 400, "invalid_request", "a parameter was repeated");
        return;
      }
    }
    const token = single(form, "token");
    if (token === null || token === undefined) {
      writeTokenError(response, 400, "invalid_request", "token is required");
      return;
    }
    if (!isRevocationToken(token)) {
      writeTokenError(response, 400, "invalid_request", "token is malformed");
      return;
    }
    // optional token_type_hint is accepted for any value and ignored; tokens
    // are looked up in one opaque map, so the hint cannot change behavior.
    // Removing the record is immediate and idempotent: resolveGrant and
    // validateGrant fail, and an unknown or already revoked token leaves the
    // map unchanged. Expired records are not resurrected.
    tokens.delete(token);
    response.writeHead(200, {
      "cache-control": "no-store",
      pragma: "no-cache",
    });
    response.end();
  }

  function consumeCode(code: string): AuthorizationCodeRecord | null {
    const record = codes.get(code);
    if (record === undefined) return null;
    codes.delete(code);
    return record;
  }

  function pruneAuthorizationCodes(): void {
    const now = Date.now();
    for (const [code, record] of codes) {
      if (record.expiresAt <= now) codes.delete(code);
    }
  }

  function pruneAccessTokens(): void {
    const now = Date.now();
    for (const [token, record] of tokens) {
      if (record.expiresAt <= now) tokens.delete(token);
    }
  }

  function redirectAuthorizationResponse(
    response: ServerResponse,
    redirectUri: string,
    parameters: Readonly<Record<string, string>>,
    state: string | undefined,
  ): void {
    const target = new URL(redirectUri);
    for (const [key, value] of Object.entries(parameters))
      target.searchParams.set(key, value);
    if (state !== undefined) target.searchParams.set("state", state);
    // RFC 9207 issuer identification, advertised in the metadata above.
    target.searchParams.set("iss", issuer);
    response.writeHead(302, {
      location: target.href,
      "cache-control": "no-store",
    });
    response.end();
  }
}

function single(
  parameters: URLSearchParams,
  name: string,
): string | null | undefined {
  const values = parameters.getAll(name);
  if (values.length === 0) return undefined;
  if (values.length > 1) return null;
  return values[0];
}

function authorizeError(
  response: ServerResponse,
  status: number,
  error: string,
  description: string,
): void {
  writeJson(response, status, { error, error_description: description });
}

const writeTokenError = authorizeError;

function writeJson(response: ServerResponse, status: number, body: unknown): void {
  response.writeHead(status, {
    "content-type": "application/json",
    "cache-control": "no-store",
  });
  response.end(JSON.stringify(body));
}

function isFormUrlEncoded(contentType: string): boolean {
  const [mediaType, ...parameters] = contentType.split(";").map((part) => part.trim());
  if (mediaType?.toLowerCase() !== "application/x-www-form-urlencoded") return false;
  for (const parameter of parameters) {
    if (parameter === "") continue;
    const [name, value, ...rest] = parameter.split("=").map((part) => part.trim().toLowerCase());
    if (rest.length > 0) return false;
    if (name !== "charset") return false;
    if (value !== "utf-8" && value !== "utf8") return false;
  }
  return true;
}

async function readBoundedBody(
  request: IncomingMessage,
  limit: number,
): Promise<string | "too-large" | "error"> {
  try {
    const declared = request.headers["content-length"];
    if (typeof declared === "string") {
      const length = Number(declared);
      if (!Number.isFinite(length) || length < 0) return "error";
      if (length > limit) {
        request.resume();
        return "too-large";
      }
    }
    const chunks: Array<Buffer> = [];
    let total = 0;
    for await (const chunk of request) {
      const buffer = typeof chunk === "string" ? Buffer.from(chunk, "utf8") : chunk as Buffer;
      total += buffer.length;
      if (total > limit) {
        request.resume();
        return "too-large";
      }
      chunks.push(buffer);
    }
    return Buffer.concat(chunks).toString("utf8");
  } catch {
    return "error";
  }
}

function constantTimeEquals(left: string, right: string): boolean {
  // Hash both sides so the comparison is over equal-length digests and the
  // length of the secret is not observable.
  const leftDigest = createHash("sha256").update(left, "utf8").digest();
  const rightDigest = createHash("sha256").update(right, "utf8").digest();
  return timingSafeEqual(leftDigest, rightDigest);
}

/** 32 random bytes as base64url: 43 characters, opaque and unguessable. */
function issueOpaqueToken(): string {
  return randomBytes(32).toString("base64url");
}

function validateRedirectUri(value: string): string | null {
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return null;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
  if (parsed.username !== "" || parsed.password !== "") return null;
  if (parsed.hash !== "") return null;
  return parsed.href;
}

function canonicalResource(value: string): string | null {
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return null;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
  if (parsed.username !== "" || parsed.password !== "") return null;
  if (parsed.hash !== "") return null;
  return parsed.href;
}

function isRevocationToken(value: string): boolean {
  return value.length > 0 && value.length <= MAX_FORM_BODY_BYTES &&
    value.trim() === value && !/[\u0000-\u001f\u007f]/.test(value);
}

function isClientId(value: string): boolean {
  return value.length > 0 && value.length <= MAX_CLIENT_ID_LENGTH &&
    value.trim() === value && !/[\u0000-\u001f\u007f]/.test(value);
}

function isValidState(value: string): boolean {
  return value.length > 0 && value.length <= MAX_STATE_LENGTH &&
    !/[\u0000-\u001f\u007f]/.test(value);
}

function identifier(value: unknown, name: string): string {
  if (
    typeof value !== "string" || value.length === 0 ||
    value.length > MAX_IDENTIFIER_LENGTH || value.trim() !== value ||
    /[\u0000-\u001f\u007f]/.test(value)
  ) {
    throw new TypeError(`${name} must be a non-empty identifier string`);
  }
  return value;
}

function parseScopeList(value: string): readonly string[] | null {
  if (value.length === 0) return [];
  const entries = value.split(" ");
  const unique: string[] = [];
  for (const entry of entries) {
    if (entry.length === 0) return null;
    if (entry.length > MAX_SCOPE_TOKEN_LENGTH || !SCOPE_TOKEN.test(entry)) return null;
    if (unique.includes(entry)) return null;
    unique.push(entry);
  }
  if (unique.length > MAX_SCOPE_COUNT) return null;
  return Object.freeze(unique);
}

function boundedScopeList(
  value: readonly string[] | undefined,
  name: string,
): readonly string[] {
  if (value === undefined)
    throw new TypeError(`${name} is required`);
  if (!Array.isArray(value))
    throw new TypeError(`${name} must be an array of scope identifiers`);
  if (value.length === 0)
    throw new TypeError(`${name} must contain at least one scope identifier`);
  if (value.length > MAX_SCOPE_COUNT)
    throw new RangeError(`${name} must contain at most ${MAX_SCOPE_COUNT} scope identifiers`);
  const scopes: string[] = [];
  for (const scope of value) {
    if (
      typeof scope !== "string" || scope.length > MAX_SCOPE_TOKEN_LENGTH ||
      !SCOPE_TOKEN.test(scope)
    ) {
      throw new TypeError(`${name} must contain non-empty scope identifier strings`);
    }
    if (scopes.includes(scope))
      throw new TypeError(`${name} must not repeat a scope identifier`);
    scopes.push(scope);
  }
  return Object.freeze(scopes);
}

function boundedResourceList(
  value: readonly string[] | undefined,
  name: string,
): readonly string[] {
  if (value === undefined)
    throw new TypeError(`${name} is required`);
  if (!Array.isArray(value))
    throw new TypeError(`${name} must be an array of resource identifiers`);
  if (value.length === 0)
    throw new TypeError(`${name} must contain at least one resource identifier`);
  if (value.length > MAX_ALLOWED_RESOURCES)
    throw new RangeError(`${name} must contain at most ${MAX_ALLOWED_RESOURCES} resource identifiers`);
  const resources: string[] = [];
  for (const resource of value) {
    if (typeof resource !== "string")
      throw new TypeError(`${name} must contain resource identifier strings`);
    const canonical = canonicalResource(resource);
    if (canonical === null)
      throw new TypeError(`${name} must contain absolute http(s) resource URLs without credentials or fragment`);
    if (resources.includes(canonical))
      throw new TypeError(`${name} must not repeat a resource identifier`);
    resources.push(canonical);
  }
  return Object.freeze(resources);
}

function validateApprovedIdentity(
  value: unknown,
  requestedScopes: readonly string[],
): LocalOAuthApprovedIdentity | null {
  if (typeof value !== "object" || value === null) return null;
  const candidate = value as { agentId?: unknown; toolScope?: unknown };
  if (
    typeof candidate.agentId !== "string" || candidate.agentId.length === 0 ||
    candidate.agentId.length > MAX_IDENTIFIER_LENGTH ||
    candidate.agentId.trim() !== candidate.agentId ||
    /[\u0000-\u001f\u007f]/.test(candidate.agentId)
  ) {
    return null;
  }
  if (!Array.isArray(candidate.toolScope) || candidate.toolScope.length === 0) return null;
  if (candidate.toolScope.length > MAX_SCOPE_COUNT) return null;
  const toolScope: string[] = [];
  for (const scope of candidate.toolScope) {
    if (typeof scope !== "string" || !requestedScopes.includes(scope)) return null;
    if (toolScope.includes(scope)) return null;
    toolScope.push(scope);
  }
  return Object.freeze({
    agentId: candidate.agentId,
    toolScope: Object.freeze(toolScope),
  });
}

function boundedInteger(
  value: number,
  name: string,
  minimum: number,
  maximum: number,
): number {
  if (!Number.isSafeInteger(value) || value < minimum || value > maximum) {
    throw new RangeError(`${name} must be an integer between ${minimum} and ${maximum}`);
  }
  return value;
}

async function listenLoopback(server: Server, port: number): Promise<void> {
  await new Promise<void>((resolve, reject) => {
    const onError = (error: Error) => reject(error);
    server.once("error", onError);
    server.listen(port, "127.0.0.1", () => {
      server.off("error", onError);
      resolve();
    });
  });
}

async function closeNodeServer(server: Server): Promise<void> {
  if (!server.listening) return;
  await new Promise<void>((resolve, reject) => {
    server.close((error) => error ? reject(error) : resolve());
  });
}
