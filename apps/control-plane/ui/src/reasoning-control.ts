/** Client-side shape of the host-advertised reasoning control contract.
 * The server remains authoritative; these helpers only prevent the UI from
 * offering or sending a mode the host never advertised. */
export type ReasoningControlCapabilities = {
  readonly api?: unknown;
  readonly modes?: unknown;
};

const KNOWN_MODES = ["provider-default", "enabled", "disabled"] as const;

export function reasoningModes(
  capabilities: ReasoningControlCapabilities | undefined,
): string[] {
  if (capabilities?.api !== true || !Array.isArray(capabilities.modes)) return [];
  return capabilities.modes.filter(
    (mode): mode is string =>
      typeof mode === "string" &&
      (KNOWN_MODES as readonly string[]).includes(mode),
  );
}

export function reasoningControlAvailable(
  capabilities: ReasoningControlCapabilities | undefined,
): boolean {
  return reasoningModes(capabilities).length > 0;
}

export function reasoningRequestControl(
  capabilities: ReasoningControlCapabilities | undefined,
  mode: string,
): { readonly mode: string } | undefined {
  return reasoningModes(capabilities).includes(mode) ? { mode } : undefined;
}
