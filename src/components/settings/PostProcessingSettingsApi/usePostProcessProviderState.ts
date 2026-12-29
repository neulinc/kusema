import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useSettings } from "../../../hooks/useSettings";
import {
  BUILT_IN_ID,
  providerLabel,
  isExternalLocalProvider,
  isKeyOptional,
  isLocalProvider,
  localFirst,
  providerGroups,
} from "@/lib/localProviders";
import { isHidden, useAdminPolicy } from "@/lib/cloudProviders";
import {
  commands,
  type PostProcessApiFormat,
  type PostProcessProvider,
} from "@/bindings";
import type { ModelOption } from "./types";
import type { DropdownOption } from "../../ui/Dropdown";

/** The "More providers…" entry at the end of the list. */
const MORE_OPTION = "__more_providers";

type PostProcessProviderState = {
  providerOptions: DropdownOption[];
  selectedProviderId: string;
  selectedProvider: PostProcessProvider | undefined;
  isCustomProvider: boolean;
  /** On this computer (built-in, Ollama or LM Studio): no key. */
  isLocalProvider: boolean;
  /** Kusema's built-in local AI: its own panel instead of a model list. */
  isBuiltIn: boolean;
  /** Bumped to check a local provider again. */
  localCheck: number;
  isAppleProvider: boolean;
  appleIntelligenceUnavailable: boolean;
  baseUrl: string;
  handleBaseUrlChange: (value: string) => void;
  isBaseUrlUpdating: boolean;
  apiFormat: PostProcessApiFormat;
  handleApiFormatChange: (value: PostProcessApiFormat) => void;
  isApiFormatUpdating: boolean;
  apiKey: string;
  handleApiKeyChange: (value: string) => void;
  isApiKeyUpdating: boolean;
  model: string;
  handleModelChange: (value: string) => void;
  modelOptions: ModelOption[];
  isModelUpdating: boolean;
  isFetchingModels: boolean;
  handleProviderSelect: (providerId: string) => void;
  handleModelSelect: (value: string) => void;
  handleModelCreate: (value: string) => void;
  handleRefreshModels: () => void;
};

const APPLE_PROVIDER_ID = "apple_intelligence";

export const usePostProcessProviderState = (): PostProcessProviderState => {
  const { t } = useTranslation();
  const [localCheck, setLocalCheck] = useState(0);
  const {
    settings,
    isUpdating,
    setPostProcessProvider,
    updatePostProcessBaseUrl,
    updatePostProcessApiFormat,
    updatePostProcessApiKey,
    updatePostProcessModel,
    fetchPostProcessModels,
    postProcessModelOptions,
  } = useSettings();

  // Settings are guaranteed to have providers after migration
  const providers = settings?.post_process_providers || [];

  const selectedProviderId = useMemo(() => {
    return settings?.post_process_provider_id || providers[0]?.id || "openai";
  }, [providers, settings?.post_process_provider_id]);

  const selectedProvider = useMemo(() => {
    return (
      providers.find((provider) => provider.id === selectedProviderId) ||
      providers[0]
    );
  }, [providers, selectedProviderId]);

  const isAppleProvider = selectedProvider?.id === APPLE_PROVIDER_ID;
  const [appleIntelligenceUnavailable, setAppleIntelligenceUnavailable] =
    useState(false);

  // Use settings directly as single source of truth
  const baseUrl = selectedProvider?.base_url ?? "";
  const apiFormat = selectedProvider?.api_format ?? "openai";
  const apiKey = settings?.post_process_api_keys?.[selectedProviderId] ?? "";
  const model = settings?.post_process_models?.[selectedProviderId] ?? "";

  // Kusema: the private ones first, and labelled so; none the administrator
  // hid (unless it's the one already chosen, so the choice stays visible).
  const policy = useAdminPolicy();
  const [showMore, setShowMore] = useState(false);
  const providerOptions = useMemo<DropdownOption[]>(() => {
    const visible = localFirst(
      providers.filter(
        (p) => !isHidden(policy, p.id) || p.id === selectedProviderId,
      ),
    );
    const { main, more } = providerGroups(
      visible,
      selectedProviderId,
      (settings?.post_process_api_keys ?? {}) as Record<string, string>,
    );
    const options = (showMore ? [...main, ...more] : main).map((provider) =>
      isLocalProvider(provider.id)
        ? {
            value: provider.id,
            // The built-in's own name already says "on this computer".
            label:
              provider.id === BUILT_IN_ID
                ? providerLabel(provider, t)
                : t("settings.postProcessing.api.provider.localName", {
                    name: provider.label,
                  }),
            description: t("settings.postProcessing.api.provider.private"),
          }
        : { value: provider.id, label: provider.label },
    );
    if (!showMore && more.length > 0)
      options.push({
        value: MORE_OPTION,
        label: t("settings.postProcessing.api.provider.more"),
        description: more.map((p) => p.label).join(", "),
      });
    return options;
  }, [providers, t, policy, selectedProviderId, showMore, settings]);

  const handleProviderSelect = useCallback(
    async (providerId: string) => {
      // Clear error state on any selection attempt (allows dismissing the error)
      setAppleIntelligenceUnavailable(false);

      if (providerId === MORE_OPTION) {
        setShowMore(true);
        return;
      }
      if (providerId === selectedProviderId) return;

      // Check Apple Intelligence availability before selecting
      if (providerId === APPLE_PROVIDER_ID) {
        const available = await commands.checkAppleIntelligenceAvailable();
        if (!available) {
          setAppleIntelligenceUnavailable(true);
          // Don't return - still set the provider so dropdown shows the selection
          // The backend gracefully handles unavailable Apple Intelligence
        }
      }

      await setPostProcessProvider(providerId);

      // Auto-fetch available models for the new provider so the model dropdown
      // reflects what's actually valid. Without this, a stale model value from
      // a previous provider/base_url can persist and silently 404 at runtime.
      // Skip when the provider isn't configured yet (no API key / empty base URL)
      // to avoid unnecessary backend errors.
      if (providerId !== APPLE_PROVIDER_ID) {
        const provider = providers.find((p) => p.id === providerId);
        const apiKey = settings?.post_process_api_keys?.[providerId] ?? "";
        const hasBaseUrl = (provider?.base_url ?? "").trim() !== "";
        const hasApiKey = apiKey.trim() !== "";

        // A local provider is checked by LocalProviderStatus instead.
        if (isLocalProvider(provider?.id)) return;
        // (The built-in local AI has its own panel.)
        if (isKeyOptional(provider?.id) ? hasBaseUrl : hasApiKey) {
          void fetchPostProcessModels(providerId);
        }
      }
    },
    [
      selectedProviderId,
      setPostProcessProvider,
      fetchPostProcessModels,
      providers,
      settings,
    ],
  );

  const handleBaseUrlChange = useCallback(
    (value: string) => {
      if (!selectedProvider || selectedProvider.id !== "custom") {
        return;
      }
      const trimmed = value.trim();
      if (trimmed && trimmed !== baseUrl) {
        void updatePostProcessBaseUrl(selectedProvider.id, trimmed);
      }
    },
    [selectedProvider, baseUrl, updatePostProcessBaseUrl],
  );

  const handleApiFormatChange = useCallback(
    (value: PostProcessApiFormat) => {
      if (value !== apiFormat) {
        void updatePostProcessApiFormat(selectedProviderId, value);
      }
    },
    [apiFormat, selectedProviderId, updatePostProcessApiFormat],
  );

  const handleApiKeyChange = useCallback(
    (value: string) => {
      const trimmed = value.trim();
      if (trimmed !== apiKey) {
        void updatePostProcessApiKey(selectedProviderId, trimmed);
      }
    },
    [apiKey, selectedProviderId, updatePostProcessApiKey],
  );

  const handleModelChange = useCallback(
    (value: string) => {
      const trimmed = value.trim();
      if (trimmed !== model) {
        void updatePostProcessModel(selectedProviderId, trimmed);
      }
    },
    [model, selectedProviderId, updatePostProcessModel],
  );

  const handleModelSelect = useCallback(
    (value: string) => {
      void updatePostProcessModel(selectedProviderId, value.trim());
    },
    [selectedProviderId, updatePostProcessModel],
  );

  const handleModelCreate = useCallback(
    (value: string) => {
      void updatePostProcessModel(selectedProviderId, value);
    },
    [selectedProviderId, updatePostProcessModel],
  );

  const handleRefreshModels = useCallback(() => {
    if (isAppleProvider) return;
    if (isExternalLocalProvider(selectedProviderId)) {
      setLocalCheck((n) => n + 1);
      return;
    }
    void fetchPostProcessModels(selectedProviderId);
  }, [fetchPostProcessModels, isAppleProvider, selectedProviderId]);

  const availableModelsRaw = postProcessModelOptions[selectedProviderId] || [];

  const modelOptions = useMemo<ModelOption[]>(() => {
    const seen = new Set<string>();
    const options: ModelOption[] = [];

    const upsert = (value: string | null | undefined) => {
      const trimmed = value?.trim();
      if (!trimmed || seen.has(trimmed)) return;
      seen.add(trimmed);
      options.push({ value: trimmed, label: trimmed });
    };

    // Add available models from API
    for (const candidate of availableModelsRaw) {
      upsert(candidate);
    }

    // Ensure current model is in the list
    upsert(model);

    return options;
  }, [availableModelsRaw, model]);

  const isBaseUrlUpdating = isUpdating(
    `post_process_base_url:${selectedProviderId}`,
  );
  const isApiFormatUpdating = isUpdating(
    `post_process_api_format:${selectedProviderId}`,
  );
  const isApiKeyUpdating = isUpdating(
    `post_process_api_key:${selectedProviderId}`,
  );
  const isModelUpdating = isUpdating(
    `post_process_model:${selectedProviderId}`,
  );
  const isFetchingModels = isUpdating(
    `post_process_models_fetch:${selectedProviderId}`,
  );

  const isCustomProvider = selectedProvider?.id === "custom";

  // No automatic fetching - user must click refresh button

  return {
    providerOptions,
    selectedProviderId,
    selectedProvider,
    isCustomProvider,
    isLocalProvider: isLocalProvider(selectedProvider?.id),
    isBuiltIn: selectedProvider?.id === BUILT_IN_ID,
    localCheck,
    isAppleProvider,
    appleIntelligenceUnavailable,
    baseUrl,
    handleBaseUrlChange,
    isBaseUrlUpdating,
    apiFormat,
    handleApiFormatChange,
    isApiFormatUpdating,
    apiKey,
    handleApiKeyChange,
    isApiKeyUpdating,
    model,
    handleModelChange,
    modelOptions,
    isModelUpdating,
    isFetchingModels,
    handleProviderSelect,
    handleModelSelect,
    handleModelCreate,
    handleRefreshModels,
  };
};
