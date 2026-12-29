/** AI providers that run on this computer (see src-tauri/src/local_providers.rs). */

/** Kusema's built-in local AI (src-tauri/src/local_ai). */
export const BUILT_IN_ID = "kusema_local";

/** A provider's name for display: the built-in's is translated; the rest
 *  are brand names. */
export const providerLabel = (
  provider: { id: string; label: string },
  t: (key: string) => string,
): string =>
  provider.id === BUILT_IN_ID
    ? t("settings.postProcessing.api.builtIn.name")
    : provider.label;

export const LOCAL_PROVIDER_IDS = [BUILT_IN_ID, "ollama", "lmstudio"] as const;

/** Shown under "More providers" unless chosen or given a key. */
export const MORE_PROVIDER_IDS = ["groq", "cerebras", "zai", "custom"] as const;

const HOW_TO: Record<string, string> = {
  ollama: "https://ollama.com/download",
  lmstudio: "https://lmstudio.ai/docs",
};

export const isLocalProvider = (id: string | undefined): boolean =>
  !!id && (LOCAL_PROVIDER_IDS as readonly string[]).includes(id);

/** No API key needed: the local providers, and Custom (usually a local server). */
export const isKeyOptional = (id: string | undefined): boolean =>
  isLocalProvider(id) || id === "custom";

export const setUpUrl = (id: string): string | undefined => HOW_TO[id];

/** Ollama and LM Studio: servers the user runs, checked by LocalProviderStatus. */
export const isExternalLocalProvider = (id: string | undefined): boolean =>
  isLocalProvider(id) && id !== BUILT_IN_ID;

/**
 * The main list and "More providers". A provider under More stays in the
 * main list when it's the one chosen or has a key saved, so an existing
 * user never loses sight of what they use.
 */
export const providerGroups = <T extends { id: string }>(
  providers: T[],
  selectedId: string,
  keys: Record<string, string>,
): { main: T[]; more: T[] } => {
  const inMore = (p: T) =>
    (MORE_PROVIDER_IDS as readonly string[]).includes(p.id) &&
    p.id !== selectedId &&
    !(keys[p.id] ?? "").trim();
  return {
    main: providers.filter((p) => !inMore(p)),
    more: providers.filter(inMore),
  };
};

/** Local providers first, in their own order; the rest as they were. */
export const localFirst = <T extends { id: string }>(providers: T[]): T[] => [
  ...providers.filter((p) => isLocalProvider(p.id)),
  ...providers.filter((p) => !isLocalProvider(p.id)),
];
