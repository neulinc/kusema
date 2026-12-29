import React from "react";
import { useTranslation } from "react-i18next";
import {
  Settings as Cog,
  Flask as FlaskConical,
  ClockRotateRight as History,
  InfoCircle as Info,
  Sparks as Sparkles,
  Cpu,
  ChatBubble as MessageCircle,
  ShieldCheck as Shield,
  Book as BookOpen,
  Microphone,
  Group,
} from "iconoir-react";
import HandyTextLogo from "./icons/HandyTextLogo";
import { useSettings } from "../hooks/useSettings";
import {
  GeneralSettings,
  AdvancedSettings,
  HistorySettings,
  AboutSettings,
  PostProcessingSettings,
  ModelsSettings,
  PrivacySettings,
} from "./settings";
import { VocabularySettings } from "./settings/vocabulary/VocabularySettings";
import { MeetingsPage } from "./meetings/MeetingsPage";
import { useAdminPolicy } from "@/lib/cloudProviders";
import { useSettingsMode } from "@/hooks/useSettingsMode";

/**
 * Sections only in Advanced settings (Debug follows the debug shortcut).
 * The AI Provider page stays: Simple hides only its prompt editor.
 */
const ADVANCED_ONLY: string[] = ["models", "advanced"];

export type SidebarSection = keyof typeof SECTIONS_CONFIG;

interface IconProps {
  width?: number | string;
  height?: number | string;
  size?: number | string;
  className?: string;
  [key: string]: any;
}

interface SectionConfig {
  labelKey: string;
  icon: React.ComponentType<IconProps>;
  /** `null` when App renders the section itself (Debug, with its handlers). */
  component: React.ComponentType | null;
  enabled: (settings: any) => boolean;
}

export const SECTIONS_CONFIG = {
  general: {
    labelKey: "sidebar.general",
    icon: Microphone,
    component: GeneralSettings,
    enabled: () => true,
  },
  assistant: {
    labelKey: "sidebar.assistant",
    icon: MessageCircle,
    // Rendered by App, which passes it navigation.
    component: null,
    enabled: () => true,
  },
  // Kusema Meetings (beta). Hidden when an administrator sets DisableMeetings.
  meetings: {
    labelKey: "sidebar.meetings",
    icon: Group,
    component: MeetingsPage,
    enabled: () => true,
  },
  privacy: {
    labelKey: "sidebar.privacy",
    icon: Shield,
    component: PrivacySettings,
    enabled: () => true,
  },
  vocabulary: {
    labelKey: "sidebar.vocabulary",
    icon: BookOpen,
    component: VocabularySettings,
    enabled: () => true,
  },
  history: {
    labelKey: "sidebar.history",
    icon: History,
    component: HistorySettings,
    enabled: () => true,
  },
  models: {
    labelKey: "sidebar.models",
    icon: Cpu,
    component: ModelsSettings,
    enabled: () => true,
  },
  advanced: {
    labelKey: "sidebar.advanced",
    icon: Cog,
    component: AdvancedSettings,
    enabled: () => true,
  },
  postprocessing: {
    labelKey: "sidebar.postProcessing",
    icon: Sparkles,
    component: PostProcessingSettings,
    // Always listed: setup, the built-in AI's messages and the memory
    // notices all point here, including for someone who chose no AI yet.
    enabled: () => true,
  },
  debug: {
    labelKey: "sidebar.debug",
    icon: FlaskConical,
    component: null,
    enabled: (settings) => settings?.debug_mode ?? false,
  },
  about: {
    labelKey: "sidebar.about",
    icon: Info,
    component: AboutSettings,
    enabled: () => true,
  },
} as const satisfies Record<string, SectionConfig>;

interface SidebarProps {
  activeSection: SidebarSection;
  onSectionChange: (section: SidebarSection) => void;
}

export const Sidebar: React.FC<SidebarProps> = ({
  activeSection,
  onSectionChange,
}) => {
  const { t } = useTranslation();
  const { settings } = useSettings();
  const policy = useAdminPolicy();
  const mode = useSettingsMode();

  const availableSections = Object.entries(SECTIONS_CONFIG)
    .filter(([_, config]) => config.enabled(settings))
    .filter(([id]) => id !== "meetings" || !policy.disable_meetings)
    .filter(
      ([id]) =>
        mode.advanced || !ADVANCED_ONLY.includes(id) || id === activeSection,
    )
    .map(([id, config]) => ({ id: id as SidebarSection, ...config }));

  return (
    <nav
      aria-label={t("sidebar.label")}
      className="flex flex-col w-44 h-full shrink-0 bg-sidebar border-e border-line items-center px-2"
    >
      <HandyTextLogo width={112} className="m-4" />
      {!mode.locked && (
        <div
          role="radiogroup"
          aria-label={t("sidebar.mode.label")}
          className="flex w-full rounded-lg border border-line p-0.5 text-xs"
        >
          {([false, true] as const).map((advanced) => (
            <button
              key={String(advanced)}
              type="button"
              role="radio"
              aria-checked={mode.advanced === advanced}
              onClick={() => void mode.setAdvanced(advanced)}
              className={`flex-1 cursor-pointer rounded-md px-1 py-1 font-medium focus:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                mode.advanced === advanced
                  ? "bg-selected text-text"
                  : "text-ink-2 hover:text-text"
              }`}
            >
              {t(advanced ? "sidebar.mode.advanced" : "sidebar.mode.simple")}
            </button>
          ))}
        </div>
      )}
      <div className="flex flex-col w-full items-stretch gap-0.5 pt-2">
        {availableSections.map((section) => {
          const Icon = section.icon;
          const isActive = activeSection === section.id;

          return (
            <button
              key={section.id}
              type="button"
              aria-current={isActive ? "page" : undefined}
              className={`flex gap-2.5 items-center h-9 px-2.5 w-full rounded-lg cursor-pointer text-start transition-colors duration-150 motion-reduce:transition-none focus:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                isActive
                  ? "bg-selected text-text"
                  : "text-ink-2 hover:bg-hover hover:text-text"
              }`}
              onClick={() => onSectionChange(section.id)}
            >
              <Icon
                width={20}
                height={20}
                strokeWidth={1.5}
                aria-hidden="true"
                className="shrink-0"
              />
              <p
                className="text-sm font-medium truncate"
                title={t(section.labelKey)}
              >
                {t(section.labelKey)}
              </p>
            </button>
          );
        })}
      </div>
    </nav>
  );
};
