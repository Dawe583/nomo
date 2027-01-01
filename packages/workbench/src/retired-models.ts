/** Model ids that earlier releases shipped as defaults are retired on sight: the
 * workspace picks from its own validated catalog or has no model at all. Any
 * GLM-family model id is also refused as a fail-closed guard even when a newer
 * catalog lists it. */
export const RETIRED_MODEL_IDS = [
  "openai-fast",
  "muse-spark-1.3-contributor-free",
  "z-ai/glm-5.3-free",
] as const;

const RETIRED_MODEL_ID_SET = new Set<string>(RETIRED_MODEL_IDS);
const GLM_FAMILY_MODEL_ID = /glm/i;

/** Whether a model id must never be offered or routed. */
export function isRetiredModelId(modelId: string): boolean {
  return RETIRED_MODEL_ID_SET.has(modelId) || GLM_FAMILY_MODEL_ID.test(modelId);
}
