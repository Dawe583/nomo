/** Public OAuth client registered with the local authorization server. */
export type LocalOAuthClient = Readonly<{
  clientId: string;
  /** Exact redirect URIs registered for this client. */
  redirectUris: readonly string[];
  clientName?: string;
}>;

/**
 * Synchronous storage boundary for registered clients. Reads are synchronous
 * because the MCP server resolves grants synchronously; a local SQLite or file
 * store can implement this interface. Implementations throw when a client ID
 * is already registered or a registration is invalid.
 */
export type LocalOAuthClientStore = Readonly<{
  get(clientId: string): LocalOAuthClient | undefined;
  register(client: LocalOAuthClient): void;
  delete(clientId: string): boolean;
}>;

export type LocalOAuthClientMode = "registered" | "legacy";

const MAX_CLIENTS = 1024;
const MAX_REDIRECTS = 16;
const MAX_REDIRECT_LENGTH = 2048;

function validText(value: unknown, max: number): value is string {
  return typeof value === "string" && value.length > 0 && value.length <= max &&
    value.trim() === value && !/[\u0000-\u001f\u007f]/.test(value);
}

/** HTTPS, or HTTP on a loopback host. Credentials and fragments are refused. */
export function isSafeLocalOAuthRedirectUri(value: unknown): value is string {
  if (!validText(value, MAX_REDIRECT_LENGTH)) return false;
  if (/[\s\\#]/.test(value)) return false;
  const match = /^(https?):\/\/([^/?]+)/i.exec(value);
  if (match === null) return false;
  const authority = match[2]!;
  if (authority.includes("@") || authority.includes("*")) return false;
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    return false;
  }
  if (parsed.username !== "" || parsed.password !== "" || parsed.hash !== "") return false;
  if (parsed.hostname === "" || parsed.hostname.includes("*")) return false;
  if (parsed.protocol === "https:") return true;
  return parsed.protocol === "http:" &&
    (parsed.hostname === "127.0.0.1" || parsed.hostname === "[::1]" || parsed.hostname === "localhost");
}

/** Validate and return a detached, immutable copy of a client registration. */
export function validateLocalOAuthClient(value: unknown): LocalOAuthClient {
  if (typeof value !== "object" || value === null || Array.isArray(value))
    throw new TypeError("OAuth client must be an object");
  const candidate = value as Record<string, unknown>;
  if (!validText(candidate.clientId, 256))
    throw new TypeError("OAuth client ID is required and must be well-formed");
  const redirects = candidate.redirectUris;
  if (!Array.isArray(redirects) || redirects.length === 0 || redirects.length > MAX_REDIRECTS)
    throw new TypeError("OAuth client must register between 1 and 16 redirect URIs");
  const copy: string[] = [];
  for (const redirect of redirects) {
    if (!isSafeLocalOAuthRedirectUri(redirect))
      throw new TypeError("OAuth redirect URI must be HTTPS or HTTP loopback, without credentials or fragment");
    if (copy.includes(redirect))
      throw new TypeError("OAuth client redirect URIs must not repeat");
    copy.push(redirect);
  }
  if (candidate.clientName !== undefined && !validText(candidate.clientName, 256))
    throw new TypeError("OAuth client name must be well-formed");
  return Object.freeze({
    clientId: candidate.clientId,
    redirectUris: Object.freeze(copy),
    ...(candidate.clientName === undefined ? {} : { clientName: candidate.clientName as string }),
  });
}

/** Create a bounded, process-local client store. */
export function createInMemoryLocalOAuthClientStore(
  initial: readonly LocalOAuthClient[] = [],
): LocalOAuthClientStore {
  if (!Array.isArray(initial))
    throw new TypeError("OAuth clients must be an array");
  const clients = new Map<string, LocalOAuthClient>();
  function register(client: LocalOAuthClient): void {
    const validated = validateLocalOAuthClient(client);
    if (clients.has(validated.clientId))
      throw new TypeError("OAuth client is already registered");
    if (clients.size >= MAX_CLIENTS)
      throw new RangeError("too many registered OAuth clients");
    clients.set(validated.clientId, validated);
  }
  for (const client of initial) register(client);
  return Object.freeze({
    get(clientId: string) {
      return clients.get(clientId);
    },
    register,
    delete(clientId: string) {
      return clients.delete(clientId);
    },
  });
}
