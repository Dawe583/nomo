/**
 * Stand-in used by public release builds. Importing provider settings from
 * other installed apps is not part of the open package, so no source is found
 * and providers are connected directly instead.
 */
import type { Workbench } from "../../../workbench/src/index.ts";

const unavailable = "Importing from another app is not part of this build. Connect the provider with an API key instead.";

export async function desktopSetup(_env: Readonly<NodeJS.ProcessEnv>) {
  return { sources: [] as never[], localDocuments: true, externalToolUndo: false };
}

export async function ompProviderSources(_env: Readonly<NodeJS.ProcessEnv>): Promise<never[]> {
  return [];
}

export async function desktopProviderModels(
  _id: unknown,
  _env: Readonly<NodeJS.ProcessEnv>,
  _workbench: Workbench,
): Promise<never> {
  throw new Error(unavailable);
}

export async function importDesktopProvider(
  _id: unknown,
  _env: Readonly<NodeJS.ProcessEnv>,
  _workbench: Workbench,
  _preferredModel?: string,
): Promise<never> {
  throw new Error(unavailable);
}
