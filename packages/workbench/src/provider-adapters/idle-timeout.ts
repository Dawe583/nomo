/**
 * A deadline on silence, not on total length. The provider must answer, and
 * then keep sending, within `idleMs`. A fixed total cut off long streamed
 * replies that were still arriving; the run's own ceiling bounds the total.
 */
export async function fetchWithIdleTimeout(
  request: typeof fetch,
  url: string | URL,
  init: RequestInit,
  signal: AbortSignal,
  idleMs: number,
): Promise<Response> {
  const idle = new AbortController();
  let timer: NodeJS.Timeout | undefined;
  const clear = () => clearTimeout(timer);
  const arm = () => {
    clear();
    timer = setTimeout(
      () => idle.abort(new DOMException("The operation timed out.", "TimeoutError")),
      idleMs,
    );
    timer.unref?.();
  };
  const combined = AbortSignal.any([signal, idle.signal]);
  arm();
  let response: Response;
  try {
    response = await request(url, { ...init, signal: combined });
  } catch (error) {
    clear();
    throw idle.signal.aborted ? idle.signal.reason : error;
  }
  if (!response.body) {
    clear();
    return response;
  }
  arm();
  const reader = response.body.getReader();
  const body = new ReadableStream<Uint8Array>({
    async pull(controller) {
      // Only time spent waiting on the provider counts, not a slow consumer.
      arm();
      try {
        const { value, done } = await reader.read();
        clear();
        if (done) controller.close();
        else controller.enqueue(value);
      } catch (error) {
        clear();
        controller.error(readFailure(error, signal, idle.signal));
      }
    },
    async cancel(reason) {
      clear();
      await reader.cancel(reason);
    },
  }, { highWaterMark: 0 });
  return new Response(body, {
    status: response.status,
    statusText: response.statusText,
    headers: response.headers,
  });
}

/** Timeouts and cancellations keep their identity; a dropped socket gets words. */
function readFailure(error: unknown, signal: AbortSignal, idle: AbortSignal): unknown {
  if (idle.aborted) return idle.reason;
  if (signal.aborted || (error instanceof DOMException && error.name === "TimeoutError")) return error;
  return new Error("Provider connection was lost before the reply finished. Retry the response.");
}
