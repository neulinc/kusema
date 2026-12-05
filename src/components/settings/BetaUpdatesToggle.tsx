import React from "react";
import { useTranslation } from "react-i18next";
import { ToggleSwitch } from "../ui/ToggleSwitch";
import { useSettings } from "../../hooks/useSettings";
import { useUpdateChannel } from "../../hooks/useUpdateChannel";

interface BetaUpdatesToggleProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

/**
 * Kusema: "Get beta updates". Hidden when an administrator sets
 * DisableBetaUpdates; shown switched off on MSI installs, which can only
 * take stable releases.
 */
export const BetaUpdatesToggle: React.FC<BetaUpdatesToggleProps> = ({
  descriptionMode = "tooltip",
  grouped = false,
}) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const { info } = useUpdateChannel();

  if (!info || info.beta_availability === "disabled_by_policy") return null;
  const msi = info.beta_availability === "msi_install";

  return (
    <ToggleSwitch
      checked={!msi && (getSetting("beta_updates") ?? false)}
      onChange={(enabled) => updateSetting("beta_updates", enabled)}
      isUpdating={isUpdating("beta_updates")}
      disabled={msi}
      label={t("settings.about.betaUpdates.label")}
      description={
        msi
          ? t("settings.about.betaUpdates.msiDescription")
          : t("settings.about.betaUpdates.description")
      }
      descriptionMode={descriptionMode}
      grouped={grouped}
    />
  );
};
