/** Kusema: what each cloud AI provider does with your text, in one line, and
 * where its own terms say so (see src-tauri/src/cloud_providers.rs). Checked
 * against the providers' pages on 2026-11-26:
 * - Anthropic: API inputs and outputs aren't used for training by default
 *   and are deleted within 30 days.
 *   https://privacy.claude.com/en/articles/7996868-is-my-data-used-for-model-training
 *   https://privacy.claude.com/en/articles/7996866-how-long-do-you-store-my-organization-s-data
 * - DeepSeek: "we directly collect, process and store your Personal Data in
 *   People's Republic of China" (privacy policy, Feb 10, 2026); its Open
 *   Platform terms are governed by PRC law.
 *   https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html
 * - Google Gemini: on unpaid services Google uses content "to provide,
 *   improve, and develop Google products", human reviewers may read it, and
 *   "Do not submit sensitive, confidential, or personal information to the
 *   Unpaid Services". Paid (a Cloud project with billing): not used to improve
 *   products. https://ai.google.dev/gemini-api/terms
 * - OpenAI: API data isn't used to train models unless you opt in; abuse
 *   monitoring logs are kept up to 30 days.
 *   https://developers.openai.com/api/docs/guides/your-data
 */
import { useEffect, useState } from "react";
import { commands, type AdminPolicy } from "@/bindings";

export interface PrivacyNote {
  /** Key under settings.postProcessing.api.privacy. */
  key: string;
  url: string;
}

export const PRIVACY_NOTES: Record<string, PrivacyNote> = {
  anthropic: {
    key: "anthropic",
    url: "https://privacy.claude.com/en/articles/7996866-how-long-do-you-store-my-organization-s-data",
  },
  deepseek: {
    key: "deepseek",
    url: "https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html",
  },
  gemini: {
    key: "gemini",
    url: "https://ai.google.dev/gemini-api/terms",
  },
  openai: {
    key: "openai",
    url: "https://developers.openai.com/api/docs/guides/your-data",
  },
  // AWS: "Amazon Bedrock does not share your content with model providers";
  // in the default retention mode "AWS may retain the data for safety and
  // abuse-prevention purposes"; global or geographic inference profiles can
  // process requests in other regions. data-retention and
  // cross-region-inference pages of the Bedrock user guide, 2026-11-26.
  bedrock_mantle: {
    key: "bedrock",
    url: "https://docs.aws.amazon.com/bedrock/latest/userguide/data-retention.html",
  },
};

export const privacyNote = (id: string | undefined): PrivacyNote | undefined =>
  id ? PRIVACY_NOTES[id] : undefined;

/** The AI providers with a built-in web search Kusema can use. */
export const BUILTIN_SEARCH: Record<string, string> = {
  anthropic: "Claude",
  openai: "OpenAI",
};

const NO_POLICY: AdminPolicy = {
  disable_web_access: false,
  disable_beta_updates: false,
  disable_meetings: false,
  max_audio_retention_days: null,
  require_consent_reminder: false,
  meetings_local_ai_only: false,
  hidden_providers: [],
  searxng_url: null,
  skip_setup: false,
  setup_role: null,
  speech_model: null,
  meetings_accuracy_pass: null,
  local_ai_model: null,
  default_ai_provider: null,
  default_ai_model: null,
  approve_downloads: false,
  settings_mode: null,
  disable_kutuma_send: false,
};

let cached: AdminPolicy | null = null;
let loading: Promise<AdminPolicy> | null = null;

/** The administrator's policy (read once at startup by the app). */
export const loadAdminPolicy = (): Promise<AdminPolicy> => {
  if (cached) return Promise.resolve(cached);
  loading ??= commands
    .getAdminPolicy()
    .then((policy) => (cached = policy))
    .catch(() => NO_POLICY);
  return loading;
};

export const useAdminPolicy = (): AdminPolicy => {
  const [policy, setPolicy] = useState<AdminPolicy>(cached ?? NO_POLICY);
  useEffect(() => {
    let live = true;
    void loadAdminPolicy().then((p) => live && setPolicy(p));
    return () => {
      live = false;
    };
  }, []);
  return policy;
};

/** Whether the administrator hid this provider. */
export const isHidden = (policy: AdminPolicy, id: string): boolean =>
  policy.hidden_providers.some((hidden) => hidden.toLowerCase() === id);
