import type { SessionView } from "./index.ts";
import {
  parseTuiClientMessage,
  parseTuiProtocolMessage,
  serializeTuiProtocolMessage,
  tuiSnapshotFromWorkbench,
  tuiTranscriptPage,
  type TuiApprovalInput,
  type TuiPaletteCommand,
  type TuiProviderStatus,
  type TuiServerEvent,
  type TuiSnapshot,
} from "./tui-protocol.ts";

/** The narrow read/write shape the transport needs, spelled out as methods
 * rather than `NodeJS.ReadableStream`/`WritableStream` because those interface
 * types do not declare the event emitter surface the framing depends on.
 * Production wiring passes the Rust child's stdio pipes (which satisfy this
 * structurally); tests pass in-memory streams. */
export type TuiTransportIo = {
  readonly input: {
    on(event: "data", listener: (chunk: Buffer | string) => void): unknown;
    on(event: "end" | "error", listener: () => void): unknown;
  };
  readonly output: {
    write(chunk: string): boolean;
    end(): void;
    on(event: "drain" | "error" | "close", listener: () => void): unknown;
  };
};

/** The structural minimum of the Workbench the server executes against. The
 * real `Workbench` satisfies it; the shape is spelled out so the boundary the
 * protocol depends on is visible in one place. */
export type TuiTransportWorkbench = {
  start(prompt: string, model?: string, key?: string): Promise<SessionView>;
  send(sessionId: string, prompt: string, key?: string): void;
  stopRun(sessionId: string): void;
  decide(
    holdId: string,
    decision: { kind: "approved" | "denied"; by: string; reason?: string },
  ): boolean;
  allViews(): readonly SessionView[];
  approvals(): readonly TuiApprovalInput[];
  subscribe(listener: () => void): () => void;
  /** Project access confirmation. Structural rather than imported so the
   * skill snapshot type does not leak into the transport surface; the wire
   * only ever carries the display-safe offer derived from it. */
  confirmProjectAccess(
    projectRoot: string,
    skills: readonly {
      id: string;
      path: string;
      content: string;
      actualHash: string;
      lockedHash: string;
      drifted: boolean;
    }[],
  ): Promise<{ readonly rootDigest: string; readonly restoredSessions: number }>;
  /** Optional cached provider projection. Declared on the structural type so
   * the status derivation narrows with `typeof` rather than an unchecked cast;
   * absent on a workbench that cannot report provider state. */
  providerModelsProjection?(): {
    activeProviderId: string | null;
    providers: readonly {
      id: string;
      name?: string;
      attached?: boolean;
      catalogStatus: "ready" | "unavailable" | "idle";
      models?: readonly {
        id: string;
        name: string;
        contextWindow?: number;
        capabilities?: readonly string[];
      }[];
    }[];
  };
};

export type TuiTransportServerOptions = {
  /** Transcript page bound; defaults to the protocol default inside the
   * snapshot adapter. The server never loads more than one page into a
   * snapshot. */
  readonly transcriptLimit?: number;
  /** Session to project before the first intent arrives. The CLI validates
   * existence at startup; the server still tolerates a stale id the same way
   * it treats any missing explicit selection: the newest session is projected
   * instead, so a deleted conversation never wedges the client on a blank
   * surface. */
  readonly initialSessionId?: string;
  readonly palette?: readonly TuiPaletteCommand[];
  readonly diagnostics?: readonly string[];
  /** A pending project-access offer. The server keeps the full material —
   * including skill content — in memory and publishes only the display-safe
   * projection on the wire. The offer leaves the snapshot when the operator
   * decides through `project.decide`: confirmed executes
   * `confirmProjectAccess` with the held material, refused drops the offer.
   * Either way the decision is exactly-once; a second intent finds no offer
   * and is rejected honestly. */
  readonly projectOffer?: {
    readonly root: string;
    readonly skills: readonly {
      id: string;
      path: string;
      content: string;
      actualHash: string;
      lockedHash: string;
      drifted: boolean;
    }[];
    readonly sandbox: string;
  };
  /** Provider status override. When absent, the server derives the status
   * from the workbench's cached provider projection when it exposes one, and
   * otherwise reports unavailable rather than guessing. */
  readonly provider?: TuiProviderStatus;
};

export type TuiTransportServer = {
  /** Stop listening, unsubscribe from the workbench and end the output
   * stream. Idempotent. */
  close(): void;
};



/** Read the cached provider projection without probing the network. A
 * workbench that does not expose the projection is reported as unavailable:
 * publishing a guessed ready state would be a lie on the wire. */
function providerStatus(
  app: TuiTransportWorkbench,
  override: TuiProviderStatus | undefined,
): TuiProviderStatus {
  if (override) return override;
  const probe = app.providerModelsProjection;
  if (typeof probe !== "function") return { status: "unavailable" };
  try {
    const projection = probe.call(app);
    const active = projection.providers.find(
      (provider) => provider.id === projection.activeProviderId,
    );
    if (!active) return { status: "setup-required" };
    if (active.catalogStatus === "ready")
      return { providerId: active.id, status: "ready" };
    return {
      providerId: active.id,
      status: "unavailable",
      detail: "provider catalog is not ready",
    };
  } catch {
    return { status: "unavailable" };
  }
}

const bounded = (error: unknown): string =>
  (error instanceof Error ? error.message : String(error)).slice(0, 500);

/** The production TUI transport server: one versioned R0 protocol peer over
 * a pair of byte streams, executing validated operator intents against a real
 * Workbench and streaming projection diffs driven by `subscribe`
 * invalidation. NDJSON framing: one envelope per line in both directions.
 *
 * Ownership boundary, deliberately narrow: the server owns the projection
 * (which session is projected) and the intent execution path. It does not
 * render, does not own palette execution or view selection (client render
 * context), does not probe providers, and never polls: every projection
 * event originates in a Workbench invalidation or an executed intent. */
export function createTuiTransportServer(
  app: TuiTransportWorkbench,
  io: TuiTransportIo,
  options: TuiTransportServerOptions = {},
): TuiTransportServer {
  const input = io.input;
  const output = io.output;

  let closed = false;
  const pendingWrites: string[] = [];
  const flushWrites = () => {
    if (closed) {
      pendingWrites.length = 0;
      return;
    }
    while (pendingWrites.length) {
      const line = pendingWrites[0]!;
      let accept = false;
      try {
        accept = output.write(line);
      } catch {
        close();
        return;
      }
      pendingWrites.shift();
      // Backpressure honesty: when the stream is full the remaining lines
      // stay queued and resume on drain; nothing is silently dropped.
      if (!accept) return;
    }
  };
  output.on("drain", flushWrites);

  // Encode every outgoing event through the versioned codec and validate the
  // line before it crosses the boundary: a server bug that produced a malformed
  // envelope fails here, in process, instead of corrupting the client.
  const emit = (event: TuiServerEvent) => {
    if (closed) return;
    const line = serializeTuiProtocolMessage(event);
    parseTuiProtocolMessage(line);
    pendingWrites.push(`${line}\n`);
    flushWrites();
  };

  const reject = (
    error: unknown,
    code: string,
    idempotencyKey?: string,
  ) => {
    emit({
      type: "intent.rejected",
      ...(idempotencyKey === undefined ? {} : { idempotencyKey }),
      error: { code, message: bounded(error) },
    });
  };

  // The projected session is server-owned. An explicit selection wins while
  // the session exists; otherwise the newest session is projected, or none.
  let activeSessionId: string | undefined = options.initialSessionId;
  const projectedSessionId = (): string | undefined => {
    const views = app.allViews();
    if (
      activeSessionId !== undefined &&
      views.some((view) => view.id === activeSessionId)
    )
      return activeSessionId;
    return views.at(-1)?.id;
  };

  // The offer is exactly-once mutable server state: present until the
  // operator decides, absent afterwards. Only the display-safe projection
  // crosses the wire; the skill content never leaves this process.
  let pendingOffer = options.projectOffer;
  const offerWire = () =>
    pendingOffer === undefined
      ? undefined
      : {
          root: pendingOffer.root,
          skills: pendingOffer.skills.map((skill) => skill.id),
          drifted: pendingOffer.skills
            .filter((skill) => skill.drifted)
            .map((skill) => ({
              id: skill.id,
              lockedHash: skill.lockedHash,
              actualHash: skill.actualHash,
            })),
          sandbox: pendingOffer.sandbox,
        };

  // The model catalog rides every snapshot rather than a dedicated event:
  // it changes only when the provider attachment changes, which already
  // forces a full publish, so a granular catalog event would add a second
  // truth for the same fact. Only the attached provider carries models —
  // idle providers are picker rows, not payload.
  const catalogWire = () => {
    const probe = app.providerModelsProjection;
    if (typeof probe !== "function") return undefined;
    try {
      const projection = probe.call(app);
      return projection.providers.map((provider) => ({
        id: provider.id,
        name: provider.name ?? provider.id,
        attached: provider.attached ?? false,
        catalogStatus: provider.catalogStatus,
        models: (provider.models ?? []).map((model) => ({
          id: model.id,
          name: model.name,
          ...(model.contextWindow === undefined
            ? {}
            : { contextWindow: model.contextWindow }),
          ...(model.capabilities === undefined
            ? {}
            : { capabilities: model.capabilities }),
        })),
      }));
    } catch {
      return undefined;
    }
  };

  // The usage panel aggregates exactly what the transcript window carries:
  // provider-reported usage events, harness-reviewer spend excluded, absent
  // numbers never flattened to zero. The window is the server's trimmed view,
  // so the panel shares its honesty limit with the transcript.
  const usageWire = () => {
    const sessionId = projectedSessionId();
    if (sessionId === undefined) return undefined;
    const view = app.allViews().find((candidate) => candidate.id === sessionId);
    if (view === undefined) return undefined;
    const records = view.events
      .filter(
        (event) =>
          event.kind === "usage" && event.payload?.source !== "harness",
      )
      .map((event) => {
        const payload = event.payload ?? {};
        const number = (key: string): number | undefined =>
          typeof payload[key] === "number" &&
          Number.isFinite(payload[key] as number) &&
          (payload[key] as number) >= 0
            ? (payload[key] as number)
            : undefined;
        return {
          seq: event.seq,
          at: event.at,
          ...(typeof payload.model === "string"
            ? { model: payload.model }
            : {}),
          ...(number("prompt_tokens") === undefined
            ? {}
            : { inputTokens: number("prompt_tokens") }),
          ...(number("completion_tokens") === undefined
            ? {}
            : { outputTokens: number("completion_tokens") }),
          ...(number("total_tokens") === undefined
            ? {}
            : { totalTokens: number("total_tokens") }),
          ...(number("cost") === undefined ? {} : { cost: number("cost") }),
        };
      });
    const tokenRecords = records.filter(
      (record) => record.totalTokens !== undefined,
    );
    const costRecords = records.filter((record) => record.cost !== undefined);
    return {
      sessionId,
      records,
      ...(tokenRecords.length === 0
        ? {}
        : {
            totalTokens: tokenRecords.reduce(
              (sum, record) => sum + (record.totalTokens ?? 0),
              0,
            ),
          }),
      ...(costRecords.length === 0
        ? {}
        : {
            totalCost: costRecords.reduce(
              (sum, record) => sum + (record.cost ?? 0),
              0,
            ),
          }),
      recordCount: records.length,
    };
  };

  const snapshotFor = (): TuiSnapshot =>
    tuiSnapshotFromWorkbench(app, {
      sessionId: projectedSessionId(),
      provider: providerStatus(app, options.provider),
      ...(options.palette === undefined ? {} : { palette: options.palette }),
      ...(options.diagnostics === undefined
        ? {}
        : { diagnostics: options.diagnostics }),
      ...(options.transcriptLimit === undefined
        ? {}
        : { transcriptLimit: options.transcriptLimit }),
      ...(offerWire() === undefined ? {} : { projectOffer: offerWire() }),
      ...(catalogWire() === undefined
        ? {}
        : { modelCatalog: catalogWire() }),
      ...(usageWire() === undefined ? {} : { usagePanel: usageWire() }),
    });

  // Incremental streaming state. The invariant: the client has either a full
  // snapshot newer than every mutation the server knows about, or a snapshot
  // plus every granular event needed to reconstruct the projection. Any doubt
  // — session switch, sequence regression, a gap in the page window, an
  // approval vanishing — is resolved by a fresh full snapshot, never by a
  // guess.
  let initialized = false;
  let streamSessionId: string | undefined;
  let sentTranscriptSeq = 0;
  let lastSessionJson = "";
  let approvalJson = new Map<string, string>();
  let lastOfferJson = "unset";
  let lastUsagePanelJson = "unset";

  const publishFull = (snapshot: TuiSnapshot) => {
    emit({ type: "snapshot", snapshot });
    initialized = true;
    streamSessionId = snapshot.session?.id;
    sentTranscriptSeq = snapshot.transcript?.latestSeq ?? 0;
    lastSessionJson = JSON.stringify(snapshot.session ?? null);
    approvalJson = new Map(
      snapshot.approvals.map((approval) => [
        approval.holdId,
        JSON.stringify(approval),
      ]),
    );
    lastOfferJson = JSON.stringify(snapshot.projectOffer ?? null);
    lastUsagePanelJson = JSON.stringify(snapshot.usagePanel ?? null);
  };

  const publish = () => {
    if (closed) return;
    let snapshot: TuiSnapshot;
    try {
      snapshot = snapshotFor();
    } catch (error) {
      // A projection that cannot be built is a server defect, not client
      // input. The diagnostic is the honest wire surface for it.
      try {
        emit({
          type: "diagnostic",
          message: `snapshot projection failed: ${bounded(error)}`,
        });
      } catch {
        // Even the diagnostic cannot be encoded; nothing truthful remains to send.
      }
      return;
    }
    try {
      if (!initialized || snapshot.session?.id !== streamSessionId) {
        publishFull(snapshot);
        return;
      }
      const offerJson = JSON.stringify(snapshot.projectOffer ?? null);
      if (offerJson !== lastOfferJson) {
        // There is no granular project.offer event: any change — arrival,
        // confirmation or refusal — republishes the full snapshot rather than
        // leaving the client rendering a decided offer.
        publishFull(snapshot);
        return;
      }
      const usagePanelJson = JSON.stringify(snapshot.usagePanel ?? null);
      if (usagePanelJson !== lastUsagePanelJson) {
        // There is no granular usage event: the panel is snapshot-only, so a
        // provider usage record arriving mid-stream would otherwise never
        // reach a client connected before the run. Same republish discipline
        // as the offer and approval-vanish paths.
        publishFull(snapshot);
        return;
      }

      const page = snapshot.transcript;
      if (page) {
        const fresh = page.events.filter((row) => row.seq > sentTranscriptSeq);
        let contiguous = true;
        if (page.latestSeq < sentTranscriptSeq) contiguous = false;
        for (let index = 0; index < fresh.length; index += 1) {
          if (fresh[index]!.seq !== sentTranscriptSeq + index + 1) {
            contiguous = false;
            break;
          }
        }
        if (!contiguous) {
          // Regression, or more events arrived than one page window holds and
          // rows scrolled out of reach: the incremental channel can no longer
          // prove completeness, so the projection restarts from a snapshot.
          publishFull(snapshot);
          return;
        }
        for (const row of fresh) {
          emit({
            type: "transcript.appended",
            sessionId: page.sessionId,
            event: row,
          });
          sentTranscriptSeq = row.seq;
        }
      }
      const sessionJson = JSON.stringify(snapshot.session ?? null);
      if (sessionJson !== lastSessionJson && snapshot.session) {
        emit({ type: "session.updated", session: snapshot.session });
        lastSessionJson = sessionJson;
      }
      const seen = new Set<string>();
      let vanished = false;
      for (const approval of snapshot.approvals) {
        seen.add(approval.holdId);
        const json = JSON.stringify(approval);
        if (approvalJson.get(approval.holdId) !== json) {
          emit({ type: "approval.changed", approval });
          approvalJson.set(approval.holdId, json);
        }
      }
      for (const holdId of approvalJson.keys())
        if (!seen.has(holdId)) vanished = true;
      if (vanished) {
        // The protocol has no approval.removed event; a hold leaving the
        // projection is republished as a full snapshot rather than patched.
        publishFull(snapshot);
      }
    } catch (error) {
      try {
        emit({
          type: "diagnostic",
          message: `projection streaming failed: ${bounded(error)}`,
        });
      } catch {
        // Nothing truthful remains to send.
      }
    }
  };

  // session.create dedupe: the in-flight promise joins concurrent retries of
  // the same key before the workbench's own persistent key dedupe can see the
  // result, so a terminal retry during startup cannot double-start a run.
  const creations = new Map<string, Promise<SessionView>>();

  const handleIntent = async (line: string) => {
    let message;
    try {
      message = parseTuiClientMessage(line);
    } catch (error) {
      reject(error, "malformed-client-message");
      return;
    }
    const intent = message.intent;
    try {
      if (intent.type === "session.create") {
        let creation = creations.get(intent.idempotencyKey);
        if (!creation) {
          creation = app.start(
            intent.prompt,
            intent.model,
            intent.idempotencyKey,
          );
          creations.set(intent.idempotencyKey, creation);
          // The workbench remembers the key once the session exists; retries
          // after that replay there, so only the in-flight window needs the map.
          creation.finally(() => {
            if (creations.get(intent.idempotencyKey) === creation)
              creations.delete(intent.idempotencyKey);
          }).catch(() => {});
        }
        const view = await creation;
        activeSessionId = view.id;
        publish();
        emit({ type: "intent.accepted", idempotencyKey: intent.idempotencyKey });
        return;
      }
      if (intent.type === "prompt.submit") {
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        app.send(intent.sessionId, intent.prompt, intent.idempotencyKey);
        publish();
        emit({ type: "intent.accepted", idempotencyKey: intent.idempotencyKey });
        return;
      }
      if (intent.type === "session.select") {
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        // Projection switching is server-local render coordination, not a
        // workbench mutation: publish immediately rather than waiting on an
        // invalidation that will never come.
        activeSessionId = intent.sessionId;
        publish();
        return;
      }
      if (intent.type === "run.stop") {
        app.stopRun(intent.sessionId);
        // No acknowledgement: the state transition streaming back through the
        // projection is the evidence, matching the protocol contract.
        return;
      }
      if (intent.type === "transcript.page") {
        const view = app
          .allViews()
          .find((candidate) => candidate.id === intent.sessionId);
        if (!view) throw new Error(`unknown session ${intent.sessionId}`);
        // Paging reads the retained in-memory window: rows the workbench has
        // already dropped for byte budget are honestly absent, signalled by
        // hasMore/nextBeforeSeq rather than invented.
        emit({
          type: "transcript.paged",
          page: tuiTranscriptPage(view, {
            ...(intent.beforeSeq === undefined
              ? {}
              : { beforeSeq: intent.beforeSeq }),
            ...(intent.limit === undefined ? {} : { limit: intent.limit }),
          }),
        });
        return;
      }
      if (intent.type === "approval.decide") {
        const decided = app.decide(intent.holdId, {
          kind: intent.decision,
          by: intent.by,
          ...(intent.reason === undefined ? {} : { reason: intent.reason }),
        });
        if (!decided)
          throw new Error(
            `hold ${intent.holdId} is not a pending approval; it is unknown, expired or already decided`,
          );
        publish();
        // The hold id is the decision's identity on the wire: approvals carry
        // no idempotency key because a repeated decision on the same hold is
        // already a no-op that decides false above.
        emit({ type: "intent.accepted", idempotencyKey: intent.holdId });
        return;
      }
      if (intent.type === "project.decide") {
        if (!pendingOffer)
          throw new Error(
            "no pending project offer; it was already decided or never existed",
          );
        const offer = pendingOffer;
        // Exactly-once: the offer leaves before the decision executes so a
        // concurrent retry of the same intent can never double-confirm.
        pendingOffer = undefined;
        if (intent.decision === "confirmed") {
          try {
            await app.confirmProjectAccess(offer.root, offer.skills);
          } catch (error) {
            // A failed confirmation must not pretend the offer is still open:
            // the operator reads the rejection and can restart with --project
            // rather than deciding twice on drifted skill material.
            publish();
            throw error;
          }
        }
        publish();
        return;
      }
      if (intent.type === "palette.execute")
        throw new Error(
          "palette execution is UI-owned render context; the transport server does not execute palette commands",
        );
      if (intent.type === "view.select")
        throw new Error(
          "view selection is client-owned render context; the transport server does not mirror client panels",
        );
      throw new Error(`unsupported intent`);
    } catch (error) {
      reject(
        error,
        "intent-execution-failed",
        "idempotencyKey" in intent ? intent.idempotencyKey : undefined,
      );
    }
  };

  const unsubscribe = app.subscribe(publish);

  const close = () => {
    if (closed) return;
    closed = true;
    pendingWrites.length = 0;
    unsubscribe();
    try {
      output.end();
    } catch {
      // The peer is already gone.
    }
  };

  output.on("error", () => close());
  output.on("close", () => close());

  let incoming = "";
  input.on("data", (chunk: Buffer | string) => {
    if (closed) return;
    incoming += chunk.toString();
    let index = incoming.indexOf("\n");
    while (index >= 0) {
      const line = incoming.slice(0, index);
      incoming = incoming.slice(index + 1);
      if (line.trim()) void handleIntent(line);
      index = incoming.indexOf("\n");
    }
  });
  input.on("end", () => close());
  input.on("error", () => close());

  // Exactly one initial full snapshot per connection, before anything else.
  publish();

  return { close };
}
