import type { ApprovalBroker, ApprovalDecision, ApprovalRecord } from "../../policy/src/index.ts";

export type HoldHandleOptions = {
  readonly pollMs?: number;
  readonly clock?: {
    readonly setTimeout: (callback: () => void, ms: number) => unknown;
    readonly clearTimeout: (handle: unknown) => void;
  };
};

export type HoldHandle = PromiseLike<ApprovalRecord> & {
  readonly holdId: string;
  readonly decide: (decision: ApprovalDecision) => boolean;
};

const defaultClock = {
  setTimeout: (callback: () => void, ms: number): ReturnType<typeof setTimeout> => setTimeout(callback, ms),
  clearTimeout: (handle: unknown): void => { clearTimeout(handle as ReturnType<typeof setTimeout>); },
};

export function holdHandle(
  broker: ApprovalBroker,
  holdId: string,
  options: HoldHandleOptions = {},
): HoldHandle {
  const clock = options.clock ?? defaultClock;
  const pollMs = options.pollMs ?? 10;

  // One polling loop per handle, started lazily on the first `then` and
  // shared by every later one. Previously each `then` chained a fresh wait,
  // so a handle inspected twice ran two pollers for one hold.
  let waiting: Promise<ApprovalRecord> | undefined;
  const wait = (): Promise<ApprovalRecord> => {
    waiting ??= new Promise((resolve, reject) => {
      const check = (): void => {
        const record = broker.get(holdId);
        if (record === undefined) {
          reject(new Error(`unknown hold ${holdId}`));
          return;
        }
        if (record.status !== "pending") {
          resolve(record);
          return;
        }
        const timer = clock.setTimeout(check, pollMs);
        // A pending hold that nobody ever decides must not keep the host
        // process alive on its own.
        if (
          typeof timer === "object" && timer !== null &&
          "unref" in timer && typeof timer.unref === "function"
        ) {
          timer.unref();
        }
      };
      check();
    });
    return waiting;
  };

  return {
    holdId,
    decide(decision: ApprovalDecision): boolean {
      return broker.decide(holdId, decision);
    },
    then<TResult1 = ApprovalRecord, TResult2 = never>(
      onfulfilled?: ((value: ApprovalRecord) => TResult1 | PromiseLike<TResult1>) | null,
      onrejected?: ((reason: unknown) => TResult2 | PromiseLike<TResult2>) | null,
    ): PromiseLike<TResult1 | TResult2> {
      return wait().then(onfulfilled, onrejected);
    },
  };
}
