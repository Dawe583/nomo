import { createServer } from "node:http";
import type { IncomingMessage, Server, ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type { AuthInfo, CallToolResult, JsonSchemaType } from "@modelcontextprotocol/server";
import { McpServer, createMcpHandler, fromJsonSchema } from "@modelcontextprotocol/server";
import { localhostHostValidation, localhostOriginValidation, toNodeHandler } from "@modelcontextprotocol/node";

import {
  createLocalProxyRpcBridge,
  type LocalProxyRpcBridge,
  type LocalProxyRpcBridgeOptions,
  type LocalProxyTool,
} from "../bin.ts";

export type LocalGrantIdentity = Readonly<{
  agentId: string;
  toolScope: readonly string[];
  expiresAt: number;
}>;

export type LocalMcpHttpServerOptions = Readonly<{
  upstreamId: string;
  proxyOptions: LocalProxyRpcBridgeOptions;
  port?: number;
  /** Issuer URL advertised by Protected Resource Metadata. When omitted, the
   * endpoint remains the local-grant-only surface and publishes no metadata. */
  authorizationServer?: string;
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
  const metadataUrl = new URL("/.well-known/oauth-protected-resource", url);
  const metadata = authorizationServer === null
    ? null
    : Object.freeze({
        resource: url.href,
        authorization_servers: [authorizationServer],
        bearer_methods_supported: ["header"],
      });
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
    if (pathname === metadataUrl.pathname || pathname === `${metadataUrl.pathname}/mcp`) {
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
    const token = bearerToken(request.headers.authorization);
    if (!token) {
      writeUnauthorized(response, "missing-grant", metadata === null ? undefined : metadataUrl);
      return;
    }
    const identity = resolveIdentity(options.resolveGrant, token, options.upstreamId);
    if (!identity) {
      writeUnauthorized(response, "invalid-or-expired-grant", metadata === null ? undefined : metadataUrl);
      return;
    }
    const authenticatedRequest = request as IncomingMessage & { auth?: AuthInfo };
    authenticatedRequest.auth = {
      token,
      clientId: identity.agentId,
      scopes: [...identity.toolScope],
      expiresAt: Math.ceil(identity.expiresAt / 1000),
    };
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

function bearerToken(value: string | undefined): string | null {
  if (typeof value !== "string") return null;
  const match = /^Bearer ([A-Za-z0-9_-]{43})$/i.exec(value);
  return match?.[1] ?? null;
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

function writeUnauthorized(
  response: ServerResponse,
  reason: "missing-grant" | "invalid-or-expired-grant",
  metadataUrl?: URL,
): void {
  const parameters: string[] = [];
  if (metadataUrl) parameters.push(`resource_metadata="${metadataUrl.href}"`);
  if (reason === "invalid-or-expired-grant") {
    parameters.push(
      'error="invalid_token"',
      'error_description="The local agent grant is invalid or expired"',
    );
  }
  const challenge = parameters.length === 0 ? "Bearer" : `Bearer ${parameters.join(", ")}`;
  response.writeHead(401, {
    "www-authenticate": challenge,
    "content-type": "application/json",
  });
  response.end(JSON.stringify({ error: "invalid_local_agent_grant", reason }));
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
