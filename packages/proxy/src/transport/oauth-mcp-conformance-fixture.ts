import { generateKeyPairSync } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import type { IncomingHttpHeaders, Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { TestContext } from "node:test";

import { keyProviderFromPkcs8 } from "../../../ledger/src/sign.ts";
import type { UpstreamEvents } from "../bin.ts";
import { startLocalMcpHttpServer, type LocalMcpHttpServer } from "./http-server.ts";
import {
  READ,
  UPSTREAM,
  WRITE,
  startAuth,
  type AuthFixtureOptions,
} from "./oauth-conformance-fixture.ts";

export type UpstreamMessage = {
  id?: number | string;
  method?: string;
  params?: { arguments?: Record<string, unknown> };
};

export type CapturedRequest = {
  method: string;
  url: string;
  headers: IncomingHttpHeaders;
  body: string;
};

const keyProvider = keyProviderFromPkcs8(
  generateKeyPairSync("ed25519").privateKey.export({ format: "der", type: "pkcs8" }),
);

export async function reservePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as AddressInfo).port;
  await new Promise<void>((resolve, reject) => server.close((error) => error ? reject(error) : resolve()));
  return port;
}

function closeHttp(server: Server): Promise<void> {
  return new Promise((resolve, reject) => {
    server.close((error) => error ? reject(error) : resolve());
    server.closeAllConnections();
  });
}

export async function startMcpFixture(
  t: TestContext,
  options: {
    auth?: AuthFixtureOptions;
    httpUpstream?: boolean;
    requiredScopes?: readonly string[];
  } = {},
) {
  const directory = await mkdtemp(join(tmpdir(), "nomo-oauth-conformance-"));
  const cleanups: Array<() => Promise<void>> = [];
  t.after(async () => {
    try {
      // MCP servers and upstreams close before the authorization server and,
      // finally, the temporary directory.
      for (const close of cleanups.reverse()) await close();
    } finally {
      await rm(directory, { recursive: true, force: true });
    }
  });
  const policyPath = join(directory, "policy.yml");
  await writeFile(policyPath, "version: 1\nrules:\n  - match: {}\n    decision: allow\n");

  const messages: UpstreamMessage[] = [];
  const requests: CapturedRequest[] = [];
  const errors: string[] = [];
  let beforeList: (() => Promise<void> | void) | undefined;

  function respond(message: UpstreamMessage): Record<string, unknown> | null {
    messages.push(message);
    if (message.id === undefined) return null;
    let result: unknown = {};
    if (message.method === "initialize") {
      result = {
        protocolVersion: "2025-11-25",
        capabilities: { tools: {} },
        serverInfo: { name: "conformance-upstream", version: "1" },
      };
    } else if (message.method === "tools/list") {
      result = {
        tools: [READ, WRITE].map((name) => ({
          name,
          inputSchema: {
            type: "object",
            properties: { value: { type: "string" } },
            additionalProperties: false,
          },
        })),
      };
    } else if (message.method === "tools/call") {
      result = {
        content: [{ type: "text", text: String(message.params?.arguments?.value ?? "ok") }],
      };
    }
    return { jsonrpc: "2.0", id: message.id, result };
  }

  let upstreamUrl: string | undefined;
  if (options.httpUpstream) {
    const upstream = createServer((request, response) => {
      const chunks: Buffer[] = [];
      request.on("data", (chunk: Buffer) => chunks.push(chunk));
      request.on("end", () => {
        const body = Buffer.concat(chunks).toString("utf8");
        requests.push({
          method: request.method ?? "",
          url: request.url ?? "",
          headers: { ...request.headers },
          body,
        });
        if (request.method === "GET") {
          response.writeHead(200, { "content-type": "text/event-stream" });
          response.flushHeaders();
          return;
        }
        if (request.method !== "POST") {
          response.writeHead(405);
          response.end();
          return;
        }
        const message = JSON.parse(body) as UpstreamMessage;
        const reply = respond(message);
        if (reply === null) {
          response.writeHead(202);
          response.end();
        } else {
          response.writeHead(200, { "content-type": "application/json" });
          response.end(JSON.stringify(reply));
        }
      });
    });
    await new Promise<void>((resolve) => upstream.listen(0, "127.0.0.1", resolve));
    cleanups.push(() => closeHttp(upstream));
    upstreamUrl = `http://127.0.0.1:${(upstream.address() as AddressInfo).port}/mcp`;
  }

  const proxyOptions = {
    policyPath,
    posture: "fail-closed" as const,
    ledgerDir: join(directory, "ledger"),
    workspace: "oauth-conformance",
    keyProvider,
    error: (line: string) => { errors.push(line); },
    ...(upstreamUrl === undefined
      ? {
          upstreamCommand: ["fixture"],
          upstreamSpawn(events: UpstreamEvents) {
            return {
              send(line: string) {
                const message = JSON.parse(line) as UpstreamMessage;
                const reply = respond(message);
                if (reply === null) return;
                if (message.method === "tools/list" && beforeList !== undefined) {
                  void Promise.resolve(beforeList()).then(() => events.onMessage(JSON.stringify(reply)));
                } else {
                  events.onMessage(JSON.stringify(reply));
                }
              },
              close() { events.onClose(0, null); },
              onStderr() { return () => {}; },
            };
          },
        }
      : { transport: "http" as const, upstreamUrl }),
  };

  const port = await reservePort();
  const resource = `http://127.0.0.1:${port}/mcp`;
  const auth = await startAuth(
    { after(fn: () => Promise<void>) { cleanups.push(fn); } },
    options.auth,
    resource,
  );
  const mcp: LocalMcpHttpServer = await startLocalMcpHttpServer({
    upstreamId: UPSTREAM,
    port,
    authorizationServer: auth.as.issuer,
    scopesSupported: [READ, WRITE],
    requiredScopes: options.requiredScopes ?? [READ],
    resolveGrant: auth.as.resolveGrant,
    validateGrant: auth.as.validateGrant,
    proxyOptions,
  });
  cleanups.push(() => mcp.close());

  function post(
    method: string,
    token?: string,
    extra: {
      headers?: Record<string, string>;
      query?: string;
      name?: string;
      params?: Record<string, unknown>;
    } = {},
  ): Promise<Response> {
    const url = new URL(mcp.url);
    if (extra.query !== undefined) url.search = extra.query;
    const name = extra.name ?? (method === "tools/call" ? READ : undefined);
    return fetch(url, {
      method: "POST",
      headers: {
        accept: "application/json, text/event-stream",
        "content-type": "application/json",
        "mcp-protocol-version": "2026-07-28",
        "mcp-method": method,
        ...(token === undefined ? {} : { authorization: `Bearer ${token}` }),
        ...(name === undefined ? {} : { "mcp-name": name }),
        ...extra.headers,
      },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method,
        params: {
          ...(method === "tools/call" ? { name, arguments: { value: "hello" } } : {}),
          ...extra.params,
          _meta: {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": { name: "nomo-conformance", version: "1" },
          },
        },
      }),
    });
  }

  return {
    ...auth,
    mcp,
    directory,
    proxyOptions,
    messages,
    requests,
    errors,
    post,
    call(token?: string, name = READ) {
      return post("tools/call", token, { name });
    },
    toolCalls() {
      return messages.filter((message) => message.method === "tools/call");
    },
    track(server: LocalMcpHttpServer): LocalMcpHttpServer {
      cleanups.push(() => server.close());
      return server;
    },
    onList(callback: (() => Promise<void> | void) | undefined) {
      beforeList = callback;
    },
  };
}
