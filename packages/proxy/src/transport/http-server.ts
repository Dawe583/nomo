import { createServer } from "node:http";
import type { IncomingMessage, Server, ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type {
  AuthInfo,
  CallToolResult,
  JsonSchemaType,
  OAuthTokenVerifier,
} from "@modelcontextprotocol/server";
import {
  McpServer,
  OAuthError,
  OAuthErrorCode,
  bearerAuthChallengeResponse,
  createMcpHandler,
  fromJsonSchema,
  getOAuthProtectedResourceMetadataUrl,
  verifyBearerToken,
} from "@modelcontextprotocol/server";
import { localhostHostValidation, localhostOriginValidation, toNodeHandler } from "@modelcontextprotocol/node";

import {
  createLocalProxyRpcBridge,
  type LocalProxyRpcBridge,
  type LocalProxyRpcBridgeOptions,
  type LocalProxyTool,
} from "../bin.ts";

export type LocalGrantIdentity = Readonly<{
  agentId: string;
  /** Registered OAuth client this grant was issued to, in registered-client mode. */
  clientId?: string;
  toolScope: readonly string[];
  expiresAt: number;
  /** RFC 8707 resource identifier this grant is bound to. When omitted the
   * grant is bound to this server's own resource URL. A grant bound to any
   * other resource is refused with 401 invalid_token. */
  resource?: string;
}>;

export type LocalMcpHttpServerOptions = Readonly<{
  upstreamId: string;
  proxyOptions: LocalProxyRpcBridgeOptions;
  port?: number;
  /** Issuer URL advertised by Protected Resource Metadata. When omitted, the
   * endpoint remains the local-grant-only surface and publishes no metadata. */
  authorizationServer?: string;
  /** Scopes this endpoint understands, advertised as `scopes_supported` in
   * Protected Resource Metadata. Each entry is an RFC 6749 scope token. */
  scopesSupported?: readonly string[];
  /** Scopes a presented grant must carry. A grant without all of them is
   * refused with 403 insufficient_scope. */
  requiredScopes?: readonly string[];
  resolveGrant: (token: string, upstreamId: string) => LocalGrantIdentity | null;
  validateGrant: (
    token: string,
    upstreamId: string,
    toolName: string,
  ) => LocalGrantIdentity | null;
}>;

export type LocalMcpHttpServer = Readonly<{
  url: URL;
  close: () => Promise<void>;
}>;

const validateHost = localhostHostValidation();
const validateOrigin = localhostOriginValidation();

/**
 * Starts the local current-spec MCP endpoint. The listener is fixed to IPv4
 * loopback, and every tool call rechecks the opaque Workbench grant before it
 * reaches the existing proxy interception path.
 */
export async function startLocalMcpHttpServer(
  options: LocalMcpHttpServerOptions,
): Promise<LocalMcpHttpServer> {
  if (!validIdentifier(options.upstreamId))
    throw new TypeError("Invalid local MCP upstream id");
  const port = options.port ?? 0;
  if (!Number.isSafeInteger(port) || port < 0 || port > 65535)
    throw new RangeError("Local MCP port must be between 0 and 65535");
  const authorizationServer = options.authorizationServer === undefined
    ? null
    : absoluteHttpUrl(options.authorizationServer, "authorizationServer");
  const scopesSupported = boundedScopeList(options.scopesSupported, "scopesSupported");
  const requiredScopes = boundedScopeList(options.requiredScopes, "requiredScopes");

  const bridge = createLocalProxyRpcBridge(options.proxyOptions);
  const maxRequestBodySize =
    options.proxyOptions.inboundMaxBytes ?? 1024 * 1024;
  const handler = createMcpHandler(
    async (context) => {
      const token = context.authInfo?.token;
      if (typeof token !== "string")
        throw new Error("Local agent grant is missing");
      const identity = resolveIdentity(options.resolveGrant, token, options.upstreamId);
      if (!identity) throw new Error("Local agent grant is invalid or expired");
      const tools = await bridge.listTools();
      const server = new McpServer({ name: "nomo-local-proxy", version: "1" });
      for (const tool of tools) {
        if (!identity.toolScope.includes(tool.name)) continue;
        registerProxyTool(server, bridge, options, token, tool);
      }
      return server;
    },
    { legacy: "reject", maxRequestBodySize },
  );
  const handleMcpRequest = toNodeHandler(handler, { maxRequestBodySize });
  const server = createServer((request, response) => {
    void handleHttpRequest(request, response).catch(() => {
      if (!response.headersSent)
        writeJson(response, 500, {
          error: "local_mcp_request_failed",
          message: "internal handler failure; the failing stage is in the proxy stderr log",
        });
      else response.destroy();
    });
  });

  try {
    await listenLoopback(server, port);
  } catch (error) {
    await handler.close();
    await bridge.close();
    throw error;
  }

  const address = server.address();
  if (!address || typeof address === "string") {
    await closeNodeServer(server);
    await handler.close();
    await bridge.close();
    throw new Error("Local MCP listener has no TCP address");
  }
  const url = new URL(`http://127.0.0.1:${address.port}/mcp`);
  // RFC 9728 path-aware well-known URL for the /mcp resource.
  const resourceMetadataUrl = getOAuthProtectedResourceMetadataUrl(url);
  const metadataPaths = new Set([
    new URL(resourceMetadataUrl).pathname,
    "/.well-known/oauth-protected-resource",
  ]);
  // The SDK builder needs a full RFC 8414 Authorization Server document, which
  // this endpoint does not host, so the static resource document is assembled
  // here. Every field an existing client relies on stays in place.
  const metadata = authorizationServer === null
    ? null
    : Object.freeze({
        resource: url.href,
        authorization_servers: [authorizationServer],
        bearer_methods_supported: ["header"],
        ...(scopesSupported === undefined ? {} : { scopes_supported: [...scopesSupported] }),
      });
  const advertisedMetadataUrl = metadata === null ? undefined : resourceMetadataUrl;
  const verifier: OAuthTokenVerifier = {
    async verifyAccessToken(token: string): Promise<AuthInfo> {
      const identity = resolveIdentity(options.resolveGrant, token, options.upstreamId);
      if (!identity) {
        throw new OAuthError(
          OAuthErrorCode.InvalidToken,
          "The local agent grant is invalid or expired",
        );
      }
      return authInfoFor(token, identity, url);
    },
  };
  const challengeOptions = {
    ...(requiredScopes === undefined ? {} : { requiredScopes: [...requiredScopes] }),
    ...(advertisedMetadataUrl === undefined ? {} : { resourceMetadataUrl: advertisedMetadataUrl }),
  };
  const verifyOptions = {
    verifier,
    expectedResource: url,
    ...challengeOptions,
  };
  let closePromise: Promise<void> | null = null;
  return Object.freeze({
    url,
    close() {
      closePromise ??= Promise.all([
        closeNodeServer(server),
        handler.close(),
        bridge.close(),
      ]).then(() => {});
      return closePromise;
    },
  });

  async function handleHttpRequest(
    request: IncomingMessage,
    response: ServerResponse,
  ): Promise<void> {
    if (!validateHost(request, response) || !validateOrigin(request, response))
      return;
    let pathname: string;
    try {
      pathname = new URL(request.url ?? "/", "http://127.0.0.1").pathname;
    } catch {
      writeJson(response, 400, { error: "invalid_request_target" });
      return;
    }
    if (metadataPaths.has(pathname)) {
      if (metadata === null) {
        writeJson(response, 404, { error: "not_found" });
        return;
      }
      if (request.method !== "GET") {
        response.writeHead(405, { allow: "GET", "content-type": "application/json" });
        response.end(JSON.stringify({ error: "method_not_allowed" }));
        return;
      }
      response.writeHead(200, {
        "content-type": "application/json",
        "cache-control": "no-store",
      });
      response.end(JSON.stringify(metadata));
      return;
    }
    if (pathname !== "/mcp") {
      writeJson(response, 404, { error: "not_found" });
      return;
    }
    if (request.method !== "POST") {
      response.writeHead(405, { allow: "POST", "content-type": "application/json" });
      response.end(JSON.stringify({ error: "method_not_allowed" }));
      return;
    }
    const authorization = request.headers.authorization;
    if (typeof authorization !== "string" || authorization.trim() === "") {
      // RFC 6750 section 3.1: when no credentials are presented the challenge
      // carries no error code.
      writeChallenge(
        response,
        401,
        advertisedMetadataUrl === undefined
          ? "Bearer"
          : `Bearer resource_metadata="${advertisedMetadataUrl}"`,
        { error: "invalid_local_agent_grant", reason: "missing-grant" },
      );
      return;
    }
    let authInfo: AuthInfo;
    try {
      authInfo = await verifyBearerToken(authorization, verifyOptions);
    } catch (error) {
      await writeWebResponse(response, bearerAuthChallengeResponse(error, challengeOptions));
      return;
    }
    const authenticatedRequest = request as IncomingMessage & { auth?: AuthInfo };
    authenticatedRequest.auth = authInfo;
    await handleMcpRequest(authenticatedRequest, response);
  }
}

function registerProxyTool(
  server: McpServer,
  bridge: LocalProxyRpcBridge,
  options: LocalMcpHttpServerOptions,
  token: string,
  tool: LocalProxyTool,
): void {
  server.registerTool(
    tool.name,
    {
      ...(tool.description !== undefined && { description: tool.description }),
      inputSchema: fromJsonSchema(tool.inputSchema as JsonSchemaType),
    },
    async (args, context) => {
      const assertCurrentGrant = (): void => {
        let identity: LocalGrantIdentity | null;
        try {
          identity = options.validateGrant(token, options.upstreamId, tool.name);
        } catch {
          identity = null;
        }
        if (!isValidIdentity(identity) || !identity.toolScope.includes(tool.name))
          throw new Error("Local agent grant is invalid or expired");
      };
      assertCurrentGrant();
      return await bridge.callTool(
        tool.name,
        asJsonObject(args),
        context.mcpReq.signal,
        assertCurrentGrant,
      ) as CallToolResult;
    },
  );
}

function resolveIdentity(
  resolve: LocalMcpHttpServerOptions["resolveGrant"],
  token: string,
  upstreamId: string,
): LocalGrantIdentity | null {
  try {
    const identity = resolve(token, upstreamId);
    return isValidIdentity(identity) ? identity : null;
  } catch {
    return null;
  }
}

function isValidIdentity(value: LocalGrantIdentity | null): value is LocalGrantIdentity {
  return value !== null &&
    validIdentifier(value.agentId) &&
    Number.isFinite(value.expiresAt) &&
    value.expiresAt > Date.now() &&
    Array.isArray(value.toolScope) &&
    value.toolScope.length > 0 &&
    value.toolScope.every(validIdentifier);
}

function authInfoFor(
  token: string,
  identity: LocalGrantIdentity,
  serverResource: URL,
): AuthInfo {
  let resource = serverResource;
  if (identity.resource !== undefined) {
    try {
      resource = new URL(identity.resource);
    } catch {
      throw new OAuthError(
        OAuthErrorCode.InvalidToken,
        "The local agent grant names an invalid resource",
      );
    }
  }
  return {
    token,
    clientId: identity.agentId,
    scopes: [...identity.toolScope],
    expiresAt: Math.ceil(identity.expiresAt / 1000),
    resource,
  };
}

const MAX_SCOPE_COUNT = 64;
const SCOPE_TOKEN = /^[\x21\x23-\x5b\x5d-\x7e]{1,64}$/;

function boundedScopeList(
  value: readonly string[] | undefined,
  name: string,
): readonly string[] | undefined {
  if (value === undefined) return undefined;
  if (!Array.isArray(value))
    throw new TypeError(`${name} must be an array of scope identifiers`);
  if (value.length === 0)
    throw new TypeError(`${name} must contain at least one scope identifier`);
  if (value.length > MAX_SCOPE_COUNT)
    throw new RangeError(`${name} must contain at most ${MAX_SCOPE_COUNT} scope identifiers`);
  const scopes: string[] = [];
  for (const scope of value) {
    if (typeof scope !== "string" || !SCOPE_TOKEN.test(scope))
      throw new TypeError(`${name} must contain non-empty scope identifier strings`);
    if (scopes.includes(scope))
      throw new TypeError(`${name} must not repeat a scope identifier`);
    scopes.push(scope);
  }
  return Object.freeze(scopes);
}

function validIdentifier(value: unknown): value is string {
  return typeof value === "string" &&
    value.length > 0 &&
    value.length <= 160 &&
    value.trim() === value &&
    !/[\u0000-\u001f\u007f]/.test(value);
}

function asJsonObject(value: unknown): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value))
    throw new TypeError("MCP tool arguments must be an object");
  return value as Record<string, unknown>;
}

function writeChallenge(
  response: ServerResponse,
  status: number,
  challenge: string,
  body: unknown,
): void {
  response.writeHead(status, {
    "www-authenticate": challenge,
    "content-type": "application/json",
  });
  response.end(JSON.stringify(body));
}

async function writeWebResponse(
  response: ServerResponse,
  web: Response,
): Promise<void> {
  const headers: Record<string, string> = {};
  web.headers.forEach((value, key) => {
    headers[key] = value;
  });
  response.writeHead(web.status, headers);
  response.end(await web.text());
}

function absoluteHttpUrl(value: string, name: string): string {
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    throw new TypeError(`${name} must be an absolute URL`);
  }
  if (
    (parsed.protocol !== "https:" && parsed.protocol !== "http:") ||
    parsed.username !== "" ||
    parsed.password !== "" ||
    parsed.search !== "" ||
    parsed.hash !== ""
  ) {
    throw new TypeError(`${name} must be an http(s) issuer URL without credentials, query or fragment`);
  }
  return parsed.href;
}

function writeJson(
  response: ServerResponse,
  status: number,
  body: unknown,
): void {
  response.writeHead(status, { "content-type": "application/json" });
  response.end(JSON.stringify(body));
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
