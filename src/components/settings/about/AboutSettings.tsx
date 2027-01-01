import React from "react";
import { useTranslation } from "react-i18next";
import { openUrl } from "@tauri-apps/plugin-opener";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { SettingContainer } from "../../ui/SettingContainer";
import { Button } from "../../ui/Button";
import { AppDataDirectory } from "../AppDataDirectory";
import { AppLanguageSelector } from "../AppLanguageSelector";
import { BetaUpdatesToggle } from "../BetaUpdatesToggle";
import { ShowWhatsNewOnUpdate } from "../ShowWhatsNewOnUpdate";
import { VersionLabel } from "../VersionLabel";
import { ThemeSelector } from "../ThemeSelector";
import { LogDirectory } from "../debug";
import { CreditsSettings } from "./CreditsSettings";

const SOURCE_URL = "https://github.com/neulinc/kusema";
const ORGANIZATIONS_URL = "https://neulinc.com/kusema";
const KUTUMA_URL = "https://neulinc.com/kutuma/";
const REPORT_URL = "https://github.com/neulinc/kusema/issues/new/choose";

export const AboutSettings: React.FC = () => {
  const { t } = useTranslation();
  const open = (url: string) => openUrl(url).catch(console.error);

  return (
    <div className="max-w-3xl w-full mx-auto space-y-6">
      <SettingsGroup title={t("settings.about.title")}>
        <AppLanguageSelector descriptionMode="tooltip" grouped={true} />
        <ThemeSelector descriptionMode="tooltip" grouped={true} />
        <SettingContainer
          title={t("settings.about.version.title")}
          description={t("settings.about.version.description")}
          grouped={true}
        >
          <VersionLabel className="text-sm font-mono" />
        </SettingContainer>

        <BetaUpdatesToggle descriptionMode="tooltip" grouped={true} />

        <ShowWhatsNewOnUpdate descriptionMode="tooltip" grouped={true} />

        <SettingContainer
          title={t("settings.about.organizations.title")}
          description={t("settings.about.organizations.description")}
          grouped={true}
        >
          <Button
            variant="secondary"
            size="md"
            onClick={() => open(ORGANIZATIONS_URL)}
          >
            {t("settings.about.organizations.button")}
          </Button>
        </SettingContainer>

        <SettingContainer
          title={t("settings.about.kutuma.title")}
          description={t("settings.about.kutuma.description")}
          grouped={true}
        >
          <Button
            variant="secondary"
            size="md"
            onClick={() => open(KUTUMA_URL)}
          >
            {t("settings.about.kutuma.button")}
          </Button>
        </SettingContainer>

        <SettingContainer
          title={t("settings.about.report.title")}
          description={t("settings.about.report.description")}
          grouped={true}
        >
          <Button
            variant="secondary"
            size="md"
            onClick={() => open(REPORT_URL)}
          >
            {t("settings.about.report.button")}
          </Button>
        </SettingContainer>

        <SettingContainer
          title={t("settings.about.sourceCode.title")}
          description={t("settings.about.sourceCode.description")}
          grouped={true}
        >
          <Button
            variant="secondary"
            size="md"
            onClick={() => open(SOURCE_URL)}
          >
            {t("settings.about.sourceCode.button")}
          </Button>
        </SettingContainer>

        <AppDataDirectory descriptionMode="tooltip" grouped={true} />
        <LogDirectory grouped={true} />
      </SettingsGroup>

      <CreditsSettings />
    </div>
  );
};
