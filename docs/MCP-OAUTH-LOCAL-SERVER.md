# Local MCP OAuth Authorization Server

This is a local-only authorization-server slice exported as `startLocalOAuthAuthorizationServer` from `@nomo/proxy`, designed for pairing with `startLocalMcpHttpServer`. It speaks the authorization-code + PKCE (S256) profile a local MCP client needs to reach the local MCP HTTP endpoint. Everything lives in process memory and disappears on `close()`.

## RFC 8414 Metadata

The server advertises RFC 8414 authorization-server metadata at `/.well-known/oauth-authorization-server`:

```json
{
  "issuer": "http://127.0.0.1:PORT/",
  "authorization_endpoint": "http://127.0.0.1:PORT/authorize",
  "token_endpoint": "http://127.0.0.1:PORT/token",
  "revocation_endpoint": "http://127.0.0.1:PORT/revoke",
  "response_types_supported": ["code"],
  "grant_types_supported": ["authorization_code"],
  "code_challenge_methods_supported": ["S256"],
  "token_endpoint_auth_methods_supported": ["none"],
  "scopes_supported": ["aws.s3.bucket.delete", "mcp:tools"],
  "authorization_response_iss_parameter_supported": true
}
```

The metadata advertises only implemented endpoints: authorization, token and RFC 7009 revocation. It does not advertise introspection, dynamic registration or refresh.

## Clients

### Registered clients

Use registered-client mode to restrict which public clients may request authorization. Supply either an initial `clients` array (stored in memory) or a `clientStore`, or set `clientMode: "registered"` to start with no clients:

```ts
import {
  createInMemoryLocalOAuthClientStore,
  startLocalOAuthAuthorizationServer,
} from "@nomo/proxy";

const clientStore = createInMemoryLocalOAuthClientStore([
  {
    clientId: "local-mcp-client",
    clientName: "Local MCP client",
    redirectUris: ["http://127.0.0.1:43123/callback"],
  },
]);

// Pass clientStore to startLocalOAuthAuthorizationServer together with
// scopesSupported, allowedResources and consent.
```

Before calling the host consent callback, the server rejects unknown client IDs and any redirect URI that is not exactly one of that client's registered redirect URIs. Matching is a simple string comparison, including for loopback ports. Registered redirect URIs must use HTTPS, or HTTP on `127.0.0.1`, `[::1]` or `localhost`, and must not contain credentials, fragments or a wildcard host. Rejections return HTTP 400 without redirecting to the client.

The same binding is checked again after consent and at the token endpoint. The token request must present the exact client ID and exact redirect URI used for authorization. Each authorization code and access token is bound to that client ID; grants from registered clients include `clientId`. Deleting a client from the store invalidates its pending authorization codes and access tokens. If the store fails or returns an invalid record, requests fail closed with HTTP 503 and existing grants are refused.

`LocalOAuthClientStore` is a synchronous interface (`get`, `register`, `delete`) that a future local persistent store can implement. Only the in-memory implementation, `createInMemoryLocalOAuthClientStore`, is provided now. It holds up to 1024 clients with up to 16 redirect URIs each. A host-provided store remains owned by the host when the server closes.

Registered clients are public clients and still use PKCE; host consent is required for every request. There is no dynamic registration `/register` endpoint.

### Legacy compatibility

When neither a client mode, `clients`, nor `clientStore` is supplied, the server currently keeps the legacy behavior so that existing callers continue to work. This transitional default is deprecated; new hosts should use registered clients. Callers that need to retain the old behavior should set `clientMode: "legacy"` explicitly. Legacy mode cannot be combined with a client registry.

In legacy mode, any client that presents a well-formed `client_id` (a non-empty string of at most 256 characters, without leading or trailing whitespace or control characters) and an absolute HTTP or HTTPS redirect URI without credentials or a fragment is passed to the host consent callback. Redirect URIs are not pre-bound to a client. The host consent callback must decide whether to trust that client and redirect URI for each request. The client ID itself is not authenticated.

## Endpoints

### `GET /authorize`

Full parameter validation including:

- `response_type` must be `code`
- `client_id` must be well-formed
- `redirect_uri` must be an absolute `http(s)` URL without credentials or fragment; in registered-client mode it must exactly match a safe redirect URI registered for that client
- `code_challenge` must be a base64url SHA-256 digest of 43 characters
- `code_challenge_method` must be `S256`
- `resource` must be a configured resource identifier
- `scope` must be a non-empty subset of supported scopes
- `state` must be well-formed if provided

After validation, the host-supplied consent callback is invoked with the validated request. The consent decision determines the flow:

- **Approved**: an opaque authorization code (43-character base64url) bound to the client, redirect URI, resource, scopes, PKCE challenge and approved agent identity is issued. The user is redirected to `redirect_uri` with `code` and `state` query parameters and an `iss` parameter carrying the server issuer.
- **Denied**: the user is redirected to `redirect_uri` with `error=access_denied` (or `error=invalid_scope`) and `error_description`, never with a `code`.
- **Throwing / over-broad consent handler**: returns HTTP 500 with JSON `{error: "server_error"}`, never a redirect.

### `POST /token`

`application/x-www-form-urlencoded` only. Parameters: `grant_type=authorization_code`, `code`, `redirect_uri`, `client_id`, `resource`, `code_verifier`.

- `code_verifier` is checked against the stored PKCE challenge via S256 constant-time comparison.
- The authorization code is single-use: consumed immediately, so replay and verifier-probing both fail closed.
- Client, redirect URI and resource are bound to the original code issuance. Mismatch returns `invalid_grant`.
- On success, an opaque 43-character bearer access token is issued with a TTL configured at server start (default 60 seconds, max 1 hour).
- The token is bound to the upstream ID and tool scope. `resolveGrant(token, upstreamId)` returns `null` for a mismatched upstream; `validateGrant(token, upstreamId, toolName)` returns `null` if the tool is not in the grant's tool scope.

### `POST /revoke`

RFC 7009 token revocation. `application/x-www-form-urlencoded` only.

- `token` is required, single and non-empty; duplicate parameters, a missing token or a malformed token return HTTP 400 JSON `{error: "invalid_request"}` with `Cache-Control: no-store`.
- Optional single `token_type_hint` is tolerated for `access_token`, `refresh_token` or an unknown hint. Hints never change behavior: the token is looked up in one opaque map and an unknown hint is still processed best-effort.
- Wrong content type returns HTTP 400 JSON `{error: "invalid_request"}`; oversized bodies return HTTP 413 JSON `{error: "invalid_request"}`. Non-POST methods return HTTP 405 with `Allow: POST`.
- A known access token is removed from the in-memory registry immediately: `resolveGrant` and `validateGrant` return `null`, and local MCP HTTP requests with that bearer token receive HTTP 401 `invalid_token`. The token never reaches the upstream MCP server.
- Unknown, expired and already revoked tokens all receive the same empty HTTP 200 response with `Cache-Control: no-store`. Revocation is idempotent and never resurrects a token; token values are never logged.
- This is single-process, in-memory revocation; it is not propagated to another process and disappears on `close()`.

### `GET /.well-known/oauth-authorization-server`

Returns the RFC 8414 metadata JSON (see above).

## Minimal Usage Sketch (from tests)

```ts
import { startLocalOAuthAuthorizationServer } from "@nomo/proxy";

// Configure the server with consent, scopes and allowed resources.
const server = await startLocalOAuthAuthorizationServer({
  port: 0, // ephemeral port
  scopesSupported: ["aws.s3.bucket.delete", "mcp:tools"],
  allowedResources: ["http://127.0.0.1:PORT/mcp"],
  consent: async (request) => {
    // Host decides approval/denial.
    return { approved: true, identity: { agentId: "registered-agent", toolScope: ["aws.s3.bucket.delete"] } };
  },
});

const { issuer, close, resolveGrant, validateGrant } = server;

// Authorize: fetch the authorize URL, present consent, receive code.
// Token: POST /token with form-encoded code + code_verifier.
// MCP: use the opaque bearer token with the local MCP HTTP server.
await close();
```

## Honest Limitations

- **Not wired into the Workbench product entrypoint yet**: this slice is not invoked by any hosted or shipped UI.
- **No dynamic client registration**: registered clients are supplied at server start or through a host-provided in-memory store. The default remains legacy mode for compatibility; enable registered clients explicitly (see [Clients](#clients)).
- **No refresh tokens**: tokens are opaque bearer tokens with a TTL; there is no refresh grant.
- **No token introspection**: no `/introspect` endpoint is provided.
- **No persistent registry**: grants and codes exist only in process memory.
- **In-process revocation only**: RFC 7009 revocation removes a token in this process, with no cross-process propagation and no persistent revocation list.
- **No multi-tenant vault**: a single process serves one local deployment.
- **MCP OAuth Milestone A remains incomplete**: this implementation covers the authorization-code + PKCE loopback slice and single-process revocation only; refresh tokens, introspection, dynamic client registration, persistence and Workbench wiring remain out of scope.
