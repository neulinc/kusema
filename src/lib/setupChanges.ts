// Rules shared by first-run Smart setup and Settings → Re-run setup:
// download sizes, whether switching to the built-in AI is pre-ticked, and
// what to say when the switch would make dictation cleanup slower. Pure, so
// they're tested without the UI (setupChanges.test.ts).
import { BUILT_IN_ID, LOCAL_PROVIDER_IDS } from "./localProviders";

/** AI cleanup this quick is fine on by default (mirrors the backend's
 * `local_ai::FAST_CLEANUP_MS`). */
export const FAST_CLEANUP_MS = 3000;

/** "697 MB", "2.9 GB". */
export const formatSize = (mb: number) =>
  mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`;

/** The settings these rules read (a subset of AppSettings). */
export interface AiSettings {
  post_process_provider_id?: string | null;
  post_process_models?: Partial<Record<string, string>> | null;
  post_process_api_keys?: Partial<Record<string, string>> | null;
  post_process_enabled?: boolean | null;
  local_ai_cleanup_ms?: Partial<Record<string, number>> | null;
}

/** Providers that need no key: they run on this computer. */
const NO_KEY = new Set<string>([
  ...LOCAL_PROVIDER_IDS,
  "custom",
  "apple_intelligence",
]);

/**
 * Whether the user has an AI they chose that's set up to work: a provider
 * other than the built-in one, with a model and (for a cloud AI) a key.
 * Switching them to the built-in AI is then never pre-ticked: it's more
 * private, but usually writes simpler notes than what they picked.
 */
export const hasChosenWorkingAi = (s: AiSettings): boolean => {
  const provider = s.post_process_provider_id ?? "";
  if (!provider || provider === BUILT_IN_ID) return false;
  if (!(s.post_process_models?.[provider] ?? "").trim()) return false;
  return NO_KEY.has(provider) || !!s.post_process_api_keys?.[provider]?.trim();
};

/** What switching dictation cleanup to `model` (built in) would mean. */
export type CleanupAfterSwitch =
  /** Nothing worth saying: cleanup is off, or quick with this model. */
  | { kind: "same" }
  /** Measured here: slower than quick. Offer to turn cleanup off. */
  | { kind: "slow"; seconds: number }
  /** Not measured yet: Kusema times it after the download and decides. */
  | { kind: "unknown" };

export const cleanupAfterSwitch = (
  s: AiSettings,
  model: string,
): CleanupAfterSwitch => {
  if (!s.post_process_enabled) return { kind: "same" };
  const ms = s.local_ai_cleanup_ms?.[model];
  if (ms === undefined || ms === null) return { kind: "unknown" };
  if (ms <= FAST_CLEANUP_MS) return { kind: "same" };
  return { kind: "slow", seconds: Math.round(ms / 100) / 10 };
};
