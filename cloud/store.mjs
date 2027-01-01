import { envValue } from './env.mjs';
import { Pool } from "pg";
import { createCipheriv, createDecipheriv, randomBytes } from "node:crypto";
import { devKeyProvider, sha256Hex } from "../packages/ledger/src/sign.ts";
import { entryHash, GENESIS_PREV } from "../packages/ledger/src/canonical.ts";
import { signingPreimage } from "../packages/ledger/src/index.ts";
import { verifyChain } from "../packages/ledger/src/verify.ts";
import { resolveVerificationKey } from "../packages/ledger/src/verify-key.ts";
import { PROVIDER_PRESETS } from "../packages/workbench/src/provider-defaults.ts";
import { deriveRunState } from "../packages/workbench/src/gui.ts";
import { assertOwner } from "./owner.mjs";
let pool;
export function database() {
  const url = envValue(process.env, 'NOMO_DATABASE_URL') ?? process.env.DATABASE_URL;
  if (!url)
    throw new Error("Cloud database is not configured.");
  return (pool ??= new Pool({
    connectionString: url,
    max: 3,
    idleTimeoutMillis: 10000,
    connectionTimeoutMillis: 10000,
  }));
}

/// Every function below that reaches a table takes `owner` as its first
/// argument and calls `assertOwner` before it resolves a client. A caller that
/// forgets the owner gets a throw, not a query against a shared workspace.
export async function transaction(owner, key, run) {
  const scope = assertOwner(owner);
  const client = await database().connect();
  try {
    await client.query("BEGIN");
    // The lock key carries the owner, so two accounts working on same-named
    // keys do not serialise against each other.
    await client.query(
      "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
      [`${scope}:${key}`],
    );
    const result = await run(client);
    await client.query("COMMIT");
    return result;
  } catch (error) {
    await client.query("ROLLBACK");
    throw error;
  } finally {
    client.release();
  }
}
export async function read(owner, key, client) {
  assertOwner(owner);
  return (
    await (client ?? database()).query(
      "SELECT document FROM public.void_cloud_state WHERE owner=$1 AND key=$2",
      [owner, key],
    )
  ).rows[0]?.document;
}
export async function write(owner, key, value, client) {
  assertOwner(owner);
  if (!client) return transaction(owner, key, (c) => write(owner, key, value, c));
  if (key.startsWith("session:") && value?.events?.length) {
    await client.query(
      "INSERT INTO public.void_cloud_events(owner,session_id,seq,event) SELECT $1,$2,(e->>'seq')::integer,e FROM jsonb_array_elements($3::jsonb) e ON CONFLICT DO NOTHING",
      [owner, value.id, JSON.stringify(value.events)],
    );
  }
  await client.query(
    "INSERT INTO public.void_cloud_state(owner,key,document) VALUES ($1,$2,$3) ON CONFLICT(owner,key) DO UPDATE SET document=EXCLUDED.document",
    [
      owner,
      key,
      JSON.stringify(
        key.startsWith("session:") && value?.events
          ? { ...value, events: value.events.slice(-200) }
          : value,
      ),
    ],
  );
}
export async function sessions(owner) {
  assertOwner(owner);
  return (
    await database().query(
      "SELECT (document - 'messages' - 'events' - 'provider' - 'connected' - 'tools' - 'upstream' - 'pending' - 'queue') || jsonb_build_object('hasPending', document->'pending' IS NOT NULL AND document->'pending' <> 'null'::jsonb, 'contextMessages', jsonb_array_length(COALESCE(document->'messages','[]'::jsonb))) AS document FROM public.void_cloud_state WHERE owner=$1 AND key LIKE 'session:%' AND document->>'workspace' NOT LIKE 'qa-%' ORDER BY document->>'createdAt' DESC",
      [owner],
    )
  ).rows.map((row) => row.document);
}
export function encrypt(value) {
  const key = Buffer.from(envValue(process.env, 'NOMO_SECRET_KEY') ?? "", "base64");
  if (key.length !== 32)
    throw new Error("Cloud encryption key is not configured.");
  const iv = randomBytes(12);
  const cipher = createCipheriv("aes-256-gcm", key, iv);
  const ciphertext = Buffer.concat([
    cipher.update(JSON.stringify(value)),
    cipher.final(),
  ]);
  return [iv, cipher.getAuthTag(), ciphertext]
    .map((b) => b.toString("base64"))
    .join(".");
}
export function decrypt(value) {
  const [iv, tag, bytes] = value
    .split(".")
    .map((s) => Buffer.from(s, "base64"));
  const cipher = createDecipheriv(
    "aes-256-gcm",
    Buffer.from(envValue(process.env, 'NOMO_SECRET_KEY') ?? "", "base64"),
    iv,
  );
  cipher.setAuthTag(tag);
  return JSON.parse(
    Buffer.concat([cipher.update(bytes), cipher.final()]).toString(),
  );
}
export async function signer() {
  if (!envValue(process.env, 'NOMO_SIGNING_KEY'))
    throw new Error("Cloud signing key missing.");
  return devKeyProvider({ env: process.env });
}

/// Verification and signing deliberately resolve their key differently.
/// `signer()` is the write path and must hold signing material. Verification
/// must not derive its answer from that same material, or anyone able to
/// replace the signing key controls both halves of the check. It goes through
/// the shared resolution instead, which prefers an out-of-band pinned public
/// half and reports the trust file for what it is.
export async function verifier() {
  const resolved = await resolveVerificationKey({ env: process.env });
  if (!resolved?.publicKey) {
    throw new Error(
      "No verification key is configured, so the cloud ledger cannot be checked. " +
        "Set NOMO_VERIFY_KEY or pin one, and keep the signing key separate from it.",
    );
  }
  return resolved.publicKey;
}
export async function append(owner, body, client) {
  assertOwner(owner);
  /// The ledger is keyed by (owner, workspace, seq), but the transaction that
  /// reaches here holds its advisory lock under the session id, and two
  /// sessions can share one workspace. Without a lock spanning the read below
  /// and the insert after it, both transactions read the same last seq, both
  /// compute seq+1, and the second insert fails on the primary key: an
  /// operation that happened leaves no entry behind, and the caller sees a
  /// unique violation instead. This lock is always taken second, after the
  /// session lock the caller already holds, so the order is the same on every
  /// path and the two cannot deadlock against each other.
  await client.query(
    "SELECT pg_advisory_xact_lock(hashtextextended($1, hashtextextended($2, 0)))",
    [owner, body.workspace],
  );
  const key = await signer();
  const previous = (
    await client.query(
      "SELECT entry FROM public.void_cloud_ledger WHERE owner=$1 AND workspace=$2 ORDER BY seq DESC LIMIT 1",
      [owner, body.workspace],
    )
  ).rows[0]?.entry;
  const hash = await entryHash(body, previous?.hash ?? GENESIS_PREV, sha256Hex);
  const id = await key.currentKeyId();
  const entry = {
    workspace: body.workspace,
    seq: (previous?.seq ?? 0) + 1,
    body,
    prev_hash: previous?.hash ?? GENESIS_PREV,
    hash,
    key_id: id,
    alg: key.alg,
    signature: `${key.alg}:${Buffer.from(await key.sign(signingPreimage(key.alg, id, hash))).toString("base64")}`,
  };
  await client.query(
    "INSERT INTO public.void_cloud_ledger(owner,workspace,seq,entry) VALUES($1,$2,$3,$4)",
    [owner, body.workspace, entry.seq, JSON.stringify(entry)],
  );
  return entry;
}
export async function ledger(owner, workspace, client) {
  assertOwner(owner);
  const entries = (
    await (client ?? database()).query(
      "SELECT entry FROM public.void_cloud_ledger WHERE owner=$1 AND workspace=$2 ORDER BY seq",
      [owner, workspace],
    )
  ).rows.map((row) => row.entry);
  // The signing key is not allowed to answer this question about itself.
  const publicKey = await verifier();
  // `PublicKeyLookup` is already either a fixed key or a resolver, so it is
  // handed over as it comes rather than being reshaped here.
  const result = await verifyChain(entries, { publicKey });
  if (!result.ok)
    throw new Error("Ledger signature or integrity verification failed.");
  return { entries, result };
}
export function event(session, kind, text, payload = {}, type) {
  const seq = (session.events.at(-1)?.seq ?? 0) + 1,
    at = new Date().toISOString();
  session.updatedAt = at;
  session.events.push({
    id: `${session.id}:${seq}`,
    sessionId: session.id,
    runId: `${session.id}:${session.generation ?? 0}`,
    seq,
    at,
    kind,
    text: String(text).slice(0, 32000),
    payload,
    type:
      type ??
      {
        user: "message.completed",
        assistant: "message.completed",
        tool: "tool.result",
        error: "run.error",
        usage: "usage.reported",
      }[kind],
    schemaVersion: 1,
  });
}
export function view(session) {
  let providerName;
  if (session.provider?.secret) {
    const config = decrypt(session.provider.secret);
    providerName =
      PROVIDER_PRESETS.find((p) => p.baseUrl === config.baseUrl)?.name ??
      new URL(config.baseUrl).hostname;
  } else if (session.provider?.mode) {
    providerName =
      PROVIDER_PRESETS.find((p) => p.id === session.provider.mode)?.name ??
      session.provider.mode;
  }
  const {
    id,
    workspace,
    model,
    title,
    status,
    events,
    createdAt,
    updatedAt,
    pinned,
    archived,
    project,
    tags,
    parentId,
    generation,
  } = session;
  return {
    id,
    workspace,
    model,
    providerName,
    agent: session.agent ?? "cloud",
    title,
    status,
    events,
    createdAt,
    updatedAt,
    pinned,
    archived,
    project,
    tags,
    parentId,
    runId: `${id}:${generation ?? 0}`,
    state: status === "running" && (session.pending || session.hasPending === true) ? "awaiting-approval" : deriveRunState(status, []),
    progress: null,
    reconcileRequired: status === "unknown",
    contextMessages: session.messages?.length ?? session.contextMessages ?? null,
    compaction: session.compaction ?? null,
    lastRecoveryJob: session.recoveryBlock?.jobId || session.lastRecoveryJob?.jobId
      ? { jobId: session.recoveryBlock?.jobId ?? session.lastRecoveryJob.jobId }
      : undefined,
  };
}
export async function eventsAfter(owner, id, after = 0) {
  assertOwner(owner);
  if (!Number.isSafeInteger(after) || after < 0)
    throw new Error("Invalid event cursor.");
  return (
    await database().query(
      "SELECT event FROM public.void_cloud_events WHERE owner=$1 AND session_id=$2 AND seq>$3 ORDER BY seq LIMIT 1000",
      [owner, id, after],
    )
  ).rows.map((row) => row.event);
}

// Keyset pages return metadata only. Search never inspects encrypted credentials.
export async function sessionPage(owner, query) {
  assertOwner(owner);
  const { createHash } = await import("node:crypto");
  // The owner is inside the signature, so a cursor minted for one account is
  // rejected by another rather than paging through a namespace it was not
  // issued for. The predicate already prevents a leak; this prevents the
  // cursor from being meaningful anywhere else.
  const signature = createHash("sha256")
    .update(owner)
    .update("\u0000")
    .update(
      [...query]
        .filter(([k]) => !["cursor", "limit"].includes(k))
        .sort()
        .toString(),
    )
    .digest("hex");
  // `owner` is bound once as $1 and written into every statement below rather
  // than assembled into a list, so a caller cannot remove it by changing a
  // filter. The event search reuses the same parameter, so the correlated
  // subquery cannot widen itself past the caller's namespace either.
  const params = [owner],
    conditions = [
      "key LIKE 'session:%'",
      "document->>'workspace' NOT LIKE 'qa-%'",
    ];
  const bind = (value) => {
    params.push(value);
    return `$${params.length}`;
  };
  if (query.get("archived") !== "all")
    conditions.push(
      `COALESCE((document->>'archived')::boolean,false)=${bind(query.get("archived") === "true")}`,
    );
  for (const key of ["status", "model", "workspace"])
    if (query.get(key))
      conditions.push(`document->>'${key}'=${bind(query.get(key))}`);
  if (query.get("q")) {
    const q = bind(`%${query.get("q").replace(/[\\%_]/g, "\\$&")}%`);
    conditions.push(
      `(document->>'title' ILIKE ${q} OR EXISTS (SELECT 1 FROM public.void_cloud_events e WHERE e.owner=$1 AND e.session_id=document->>'id' AND e.event->>'text' ILIKE ${q}))`,
    );
  }
  for (const [key, op] of [
    ["from", ">="],
    ["to", "<="],
  ])
    if (query.get(key))
      conditions.push(`document->>'createdAt' ${op} ${bind(query.get(key))}`);
  const total = Number(
    (
      await database().query(
        `SELECT count(*) FROM public.void_cloud_state WHERE owner=$1 AND ${conditions.join(" AND ")}`,
        params,
      )
    ).rows[0].count,
  );
  const sort = ["title", "createdAt", "updatedAt", "model", "status"].includes(
    query.get("sort"),
  )
    ? query.get("sort")
    : "createdAt";
  const order = query.get("order") === "asc" ? "ASC" : "DESC",
    sign = order === "ASC" ? ">" : "<";
  const column = `COALESCE(document->>'${sort}','')`;
  if (query.get("cursor")) {
    const cursor = JSON.parse(
      Buffer.from(query.get("cursor"), "base64url").toString(),
    );
    if (
      cursor.filter !== signature ||
      typeof cursor.last !== "string" ||
      typeof cursor.id !== "string"
    )
      throw new Error("Invalid cursor.");
    conditions.push(
      `(${column},key) ${sign} (${bind(cursor.last)},${bind(cursor.id)})`,
    );
  }
  const limit = Math.min(100, Math.max(1, Number(query.get("limit")) || 50));
  const rows = (
    await database().query(
        `SELECT (document - 'messages' - 'events' - 'provider' - 'connected' - 'tools' - 'upstream' - 'pending' - 'queue') || jsonb_build_object('hasPending', document->'pending' IS NOT NULL AND document->'pending' <> 'null'::jsonb) AS metadata, jsonb_array_length(COALESCE(document->'messages','[]'::jsonb)) AS message_count FROM public.void_cloud_state WHERE owner=$1 AND ${conditions.join(" AND ")} ORDER BY ${column} ${order},key ${order} LIMIT ${bind(limit + 1)}`,
      params,
    )
  ).rows;
  const hasMore = rows.length > limit,
    items = rows.slice(0, limit).map((r) => ({
      ...view({ ...r.metadata, events: [] }),
      messageCount: r.message_count,
      contextMessages: r.message_count,
    })),
    last = items.at(-1);
  return {
    items,
    sessions: items,
    total,
    hasMore,
    nextCursor: hasMore
      ? Buffer.from(
          JSON.stringify({
            filter: signature,
            last: last?.[sort] ?? "",
            id: `session:${last.id}`,
          }),
        ).toString("base64url")
      : null,
    asOf: new Date().toISOString(),
    scope: "retained-history",
  };
}
export async function ledgerPage(owner, workspace, query) {
  assertOwner(owner);
  const { createHash } = await import("node:crypto");
  const signature = createHash("sha256")
    .update(owner)
    .update("\u0000")
    .update(workspace)
    .update("\u0000")
    .update(
      [...query]
        .filter(([k]) => !["cursor", "limit"].includes(k))
        .sort()
        .toString(),
    )
    .digest("hex");
  const params = [owner, workspace],
    conditions = ["workspace=$2"],
    bind = (v) => {
      params.push(v);
      return `$${params.length}`;
    };
  for (const key of ["tool", "klass", "decision"])
    if (query.get(key))
      conditions.push(`entry->'body'->>'${key}'=${bind(query.get(key))}`);
  if (query.get("outcome"))
    conditions.push(
      `entry->'body'->>'decision'=${bind(`execute:${query.get("outcome")}`)}`,
    );
  if (query.get("q"))
    conditions.push(
      `entry->'body'::text ILIKE ${bind(`%${query.get("q").replace(/[\\%_]/g, "\\$&")}%`)}`.replace(
        "entry->'body'::text",
        "(entry->'body')::text",
      ),
    );
  for (const [key, op] of [
    ["from", ">="],
    ["to", "<="],
  ])
    if (query.get(key))
      conditions.push(`entry->'body'->>'at' ${op} ${bind(query.get(key))}`);
  const total = Number(
      (
        await database().query(
          `SELECT count(*) FROM public.void_cloud_ledger WHERE owner=$1 AND ${conditions.join(" AND ")}`,
          params,
        )
      ).rows[0].count,
    ),
    asc = query.get("order") === "asc";
  if (query.get("cursor")) {
    const cursor = JSON.parse(
      Buffer.from(query.get("cursor"), "base64url").toString(),
    );
    if (cursor.filter !== signature || !Number.isSafeInteger(cursor.seq))
      throw new Error("Invalid cursor.");
    conditions.push(`seq ${asc ? ">" : "<"} ${bind(cursor.seq)}`);
  }
  const limit = Math.min(100, Math.max(1, Number(query.get("limit")) || 50));
  const rows = (
      await database().query(
        `SELECT entry FROM public.void_cloud_ledger WHERE owner=$1 AND ${conditions.join(" AND ")} ORDER BY seq ${asc ? "ASC" : "DESC"} LIMIT ${bind(limit + 1)}`,
        params,
      )
    ).rows.map((r) => r.entry),
    hasMore = rows.length > limit,
    items = rows.slice(0, limit).map((e) => ({
      seq: e.seq,
      ...e.body,
      prev_hash: e.prev_hash,
      hash: e.hash,
      digest: e.hash,
    }));
  return {
    items,
    entries: items,
    total,
    hasMore,
    nextCursor: hasMore
      ? Buffer.from(
          JSON.stringify({ filter: signature, seq: items.at(-1).seq }),
        ).toString("base64url")
      : null,
    scope: workspace,
    asOf: new Date().toISOString(),
    verified: false,
    integrity: null,
    signed: true,
    verificationRequired: true,
  };
}

export async function allEvents(owner, id, client) {
  assertOwner(owner);
  return (
    await (client ?? database()).query(
      "SELECT event FROM public.void_cloud_events WHERE owner=$1 AND session_id=$2 ORDER BY seq",
      [owner, id],
    )
  ).rows.map((row) => row.event);
}
