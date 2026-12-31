/** Display forms only. Raw values stay available in titles and detail views. */
export const toolLabel = (name: unknown): string =>
  String(name ?? "").replace(/^(?:void|nomo)_([a-z]+)_/, "$1.").replace(/^(?:void|nomo)_/, "");
export const shortId = (id: unknown): string => {
  const value = String(id ?? "");
  return /^[0-9a-f]{8}-[0-9a-f-]{20,}/i.test(value) ? value.slice(0, 8) : value;
};
