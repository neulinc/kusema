import React from "react";
import { useTranslation } from "react-i18next";
import { ToggleSwitch } from "../ui/ToggleSwitch";
import { useSettings } from "../../hooks/useSettings";
import { BUILT_IN_ID } from "@/lib/localProviders";

interface PostProcessingToggleProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

export const PostProcessingToggle: React.FC<PostProcessingToggleProps> =
  React.memo(({ descriptionMode = "tooltip", grouped = false }) => {
    const { t, i18n } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();

    const enabled = getSetting("post_process_enabled") || false;
    // How long the built-in model's cleanup takes here, measured after its
    // download and by real cleanups: cloud AI is quick, so only this one.
    const provider = getSetting("post_process_provider_id");
    const model = getSetting("post_process_models")?.[BUILT_IN_ID];
    const ms =
      provider === BUILT_IN_ID && model
        ? getSetting("local_ai_cleanup_ms")?.[model]
        : undefined;
    const note =
      ms !== undefined && ms !== null
        ? t("settings.debug.postProcessingToggle.cost", {
            seconds: (ms / 1000).toLocaleString(i18n.language, {
              maximumFractionDigits: 1,
              minimumFractionDigits: 1,
            }),
          })
        : undefined;

    return (
      <ToggleSwitch
        checked={enabled}
        onChange={(enabled) => updateSetting("post_process_enabled", enabled)}
        isUpdating={isUpdating("post_process_enabled")}
        label={t("settings.debug.postProcessingToggle.label")}
        description={t("settings.debug.postProcessingToggle.description")}
        descriptionMode={descriptionMode}
        grouped={grouped}
        note={note}
      />
    );
  });
