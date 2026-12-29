import React from "react";
import { useTranslation } from "react-i18next";
import { type } from "@tauri-apps/plugin-os";
import { MicrophoneSelector } from "../MicrophoneSelector";
import { ChannelSelector } from "../ChannelSelector";
import { MicCheckSettings } from "../MicCheckSettings";
import { KusemaKeySettings } from "../KusemaKeySettings";
import { SimplerKeysCard } from "./SimplerKeysCard";
import { ContinuousDictationSettings } from "../ContinuousDictationSettings";
import { VoiceEditingSettings } from "../VoiceEditingSettings";
import { CleanupSettings } from "../CleanupSettings";
import { RecordingGlowSettings } from "../RecordingGlowSettings";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { OutputDeviceSelector } from "../OutputDeviceSelector";
import { AudioFeedback } from "../AudioFeedback";
import { useSettings } from "../../../hooks/useSettings";
import { VolumeSlider } from "../VolumeSlider";
import { MuteWhileRecording } from "../MuteWhileRecording";
import { FirstWinsCard } from "./FirstWinsCard";
import { ModelSettingsCard } from "./ModelSettingsCard";
import { PreferredLanguages } from "../PreferredLanguages";
import { ChineseScriptSetting } from "../ChineseScript";
import { isChinese } from "@/lib/utils/languageSuggestions";
import { useSettingsMode } from "@/hooks/useSettingsMode";
import { RerunSetup } from "./RerunSetup";

export const GeneralSettings: React.FC<{
  onOpenPostProcessing?: () => void;
}> = ({ onOpenPostProcessing }) => {
  const { t } = useTranslation();
  const { audioFeedbackEnabled, getSetting } = useSettings();
  const isWindows = type() === "windows";
  // Simple hides the finer sound and display settings (Advanced shows all).
  // One the user has changed from its default stays visible in Simple, so
  // nothing they rely on disappears without a trace.
  const { advanced } = useSettingsMode();
  const isDefaultDevice = (name: string | null | undefined) =>
    !name || name.toLowerCase() === "default";
  const show = {
    glow:
      advanced ||
      getSetting("glow_enabled") === false ||
      getSetting("glow_dictation") === true ||
      getSetting("dictation_sounds") === false ||
      (getSetting("glow_thickness") ?? 24) !== 24 ||
      (getSetting("glow_intensity") ?? 80) !== 80,
    channel: advanced || getSetting("selected_channel") != null,
    mute: advanced || getSetting("mute_while_recording") === true,
    // The output device and volume only matter with feedback sounds on.
    feedback:
      advanced ||
      audioFeedbackEnabled ||
      !isDefaultDevice(getSetting("selected_output_device")) ||
      (getSetting("audio_feedback_volume") ?? 1) !== 1,
  };
  // Only for Chinese speakers, or anyone who already picked a script.
  const pickedScript =
    (getSetting("chinese_script") ?? "as_transcribed") !== "as_transcribed";
  const speaksChinese =
    (getSetting("spoken_languages") ?? []).some(isChinese) || pickedScript;
  return (
    <div className="max-w-3xl w-full mx-auto space-y-6">
      <SimplerKeysCard />
      <FirstWinsCard />
      <KusemaKeySettings />
      <ContinuousDictationSettings />
      {isWindows && <VoiceEditingSettings />}
      {isWindows && show.glow && <RecordingGlowSettings />}
      <CleanupSettings onOpenPostProcessing={onOpenPostProcessing} />
      <SettingsGroup title={t("settings.languages.title")}>
        <PreferredLanguages descriptionMode="tooltip" grouped={true} />
        {speaksChinese && (advanced || pickedScript) && (
          <ChineseScriptSetting descriptionMode="tooltip" grouped={true} />
        )}
      </SettingsGroup>
      <ModelSettingsCard />
      <SettingsGroup title={t("settings.sound.title")}>
        <MicrophoneSelector descriptionMode="tooltip" grouped={true} />
        {show.channel && (
          <ChannelSelector descriptionMode="tooltip" grouped={true} />
        )}
        <MicCheckSettings />
        {show.mute && (
          <MuteWhileRecording descriptionMode="tooltip" grouped={true} />
        )}
        {show.feedback && (
          <>
            <AudioFeedback descriptionMode="tooltip" grouped={true} />
            <OutputDeviceSelector
              descriptionMode="tooltip"
              grouped={true}
              disabled={!audioFeedbackEnabled}
            />
            <VolumeSlider disabled={!audioFeedbackEnabled} />
          </>
        )}
      </SettingsGroup>
      <RerunSetup />
    </div>
  );
};
