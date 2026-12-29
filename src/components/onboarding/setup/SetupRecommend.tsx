import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type BuiltInModelStatus,
  type HardwareCheck,
  type Recommendation,
} from "@/bindings";
import { Button } from "../../ui/Button";
import { Radio } from "../../ui/Radio";
import { useOnboardingStore } from "../onboardingStore";
import { SetupScreen } from "./SetupScreen";

interface SetupRecommendProps {
  progress: { index: number; count: number };
  download: React.ReactNode;
  /** A speech model's name, for the list. */
  speechName: (id: string) => string;
  /** Switch setup's speech download to this model. */
  pickSpeechModel: (id: string) => void;
  onBack: () => void;
  onContinue: () => void;
}

const size = (mb: number) =>
  mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb} MB`;
const gb = (mb: number) => Math.round(mb / 1024);

/** "none": no built-in AI; "other": cloud, Ollama or LM Studio, set up next. */
type AiChoice = string | "none" | "other";

/**
 * Smart setup: checks this computer, then suggests a speech model, the
 * meetings accuracy pass and a built-in AI, with every download's size.
 * Nothing downloads until Continue.
 */
export const SetupRecommend: React.FC<SetupRecommendProps> = ({
  progress,
  download,
  speechName,
  pickSpeechModel,
  onBack,
  onContinue,
}) => {
  const { t } = useTranslation();
  const store = useOnboardingStore();
  const role = store.role ?? "general";
  const language = store.languages[0] ?? "en";
  const [hardware, setHardware] = useState<HardwareCheck | null>(null);
  const [rec, setRec] = useState<Recommendation | null>(null);
  const [models, setModels] = useState<BuiltInModelStatus[]>([]);
  const [runtimeMb, setRuntimeMb] = useState(0);
  const [customize, setCustomize] = useState(false);
  const [accuracy, setAccuracy] = useState(false);
  const [ai, setAi] = useState<AiChoice>("none");
  const [privileged, setPrivileged] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let gone = false;
    (async () => {
      const check = await commands.checkHardware();
      if (gone) return;
      setHardware(check);
      const [r, status] = await Promise.all([
        commands.getSetupRecommendation(role, language, null),
        commands.getLocalAiStatus(),
      ]);
      if (gone) return;
      setRec(r);
      setModels(status.models);
      setRuntimeMb(status.runtime_ready ? 0 : status.runtime_size_mb);
      setAccuracy(r.accuracy.ticked);
      setAi(store.otherAi ? "other" : (r.local_ai.model ?? "none"));
      setPrivileged(r.privileged.on);
    })().catch(console.error);
    return () => {
      gone = true;
    };
  }, [role, language]);

  const chosen = models.find((m) => m.id === ai);
  // Privileged mode needs a model that writes full notes (the backend's rule).
  const privilegedAllowed = chosen?.notes === "full";

  const accept = async () => {
    if (!rec) return;
    setBusy(true);
    const localModel = chosen ? chosen.id : "";
    if (!store.preview) {
      await commands.applySetupChoices({
        role,
        role_defaults: true,
        accuracy: rec.accuracy.shown ? accuracy : null,
        local_ai_model: ai === "other" ? null : localModel,
        privileged: rec.privileged.shown
          ? privileged && privilegedAllowed
          : null,
        // Built-in AI cleans up dictation by default only on a graphics
        // card; on the processor it would hold up each dictation.
        ai_cleanup: ai === "other" ? null : !!chosen && rec.tier === "gpu",
      });
      // Downloads start now that their sizes were shown and accepted: the
      // speech model first, then the AI, then accuracy.
      useOnboardingStore.getState().set({ speechAccepted: true });
      if (rec.speech.model) pickSpeechModel(rec.speech.model);
      commands
        .approveSetupDownloads(null, localModel || null)
        .catch(console.error);
    }
    store.set({
      otherAi: ai === "other",
      speedCheck: rec.speech.speed_check_needed,
    });
    setBusy(false);
    onContinue();
  };

  const tick = (
    checked: boolean,
    onChange: (v: boolean) => void,
    label: React.ReactNode,
    note?: React.ReactNode,
    disabled = false,
  ) => (
    <label className="flex cursor-pointer items-start gap-[10px]">
      <input
        type="checkbox"
        className="mt-[3px] size-[16px] shrink-0 accent-background-ui focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
        checked={checked}
        disabled={disabled}
        onChange={(ev) => onChange(ev.target.checked)}
      />
      <span className="flex flex-col">
        <span className="font-medium">{label}</span>
        {note && <span className="text-small text-ink-2">{note}</span>}
      </span>
    </label>
  );

  const noAiReason = (() => {
    const reason = rec?.local_ai.none_reason;
    if (!reason) return null;
    switch (reason.kind) {
      case "basic_computer":
        return t("onboarding.setup.recommend.ai.basic");
      case "not_enough_memory":
        return t("onboarding.setup.recommend.ai.memory", {
          need: reason.need_gb,
          free: reason.free_gb,
        });
      case "not_enough_disk":
        return t("onboarding.setup.recommend.ai.disk");
      case "policy":
        return t("onboarding.setup.recommend.ai.policy");
      case "unsupported":
        return t("onboarding.setup.recommend.ai.unsupported");
    }
  })();

  const aiNote = (m: BuiltInModelStatus) =>
    [
      t(
        m.notes === "full"
          ? "onboarding.setup.recommend.ai.fullNotes"
          : "onboarding.setup.recommend.ai.extractNotes",
      ),
      m.origin === "us_eu" ? t("onboarding.setup.recommend.ai.usEu") : null,
    ]
      .filter(Boolean)
      .join(" ");

  const fitting = rec
    ? models.filter((m) => rec.local_ai.fitting.includes(m.id) && m.allowed)
    : [];

  const aiRow = (value: AiChoice, label: string, note?: string) => (
    <button
      key={value}
      type="button"
      role="radio"
      aria-checked={ai === value}
      onClick={() => setAi(value)}
      className="flex cursor-pointer items-start gap-[10px] text-start focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
    >
      <Radio checked={ai === value} className="mt-[2px]" />
      <span className="flex flex-col">
        <span className="font-medium">{label}</span>
        {note && <span className="text-small text-ink-2">{note}</span>}
      </span>
    </button>
  );

  // What choosing a built-in model downloads: the model, and the runtime
  // with the first one.
  const aiSize = (m: BuiltInModelStatus) =>
    m.downloaded ? 0 : m.size_mb + runtimeMb;

  const aiTitle = (m: BuiltInModelStatus) =>
    aiSize(m) > 0
      ? t("onboarding.setup.recommend.ai.title", {
          model: m.label,
          size: size(aiSize(m)),
        })
      : t("onboarding.setup.recommend.ai.titleDownloaded", { model: m.label });

  const total = rec
    ? (rec.speech_size_mb || 0) +
      (rec.accuracy.shown && accuracy && !rec.accuracy.downloaded
        ? rec.accuracy.size_mb
        : 0) +
      (chosen && !chosen.downloaded ? chosen.size_mb + runtimeMb : 0)
    : 0;

  return (
    <SetupScreen
      progress={progress}
      title={
        rec
          ? t("onboarding.setup.recommend.title")
          : t("onboarding.setup.recommend.checking")
      }
      sub={
        hardware
          ? t("onboarding.setup.recommend.computer", {
              ram: gb(hardware.info.ram_total_mb),
              cpu: hardware.info.cpu_name,
              threads: hardware.info.threads,
            }) +
            (hardware.info.gpu_name && hardware.info.gpu_usable
              ? " " +
                t("onboarding.setup.recommend.gpu", {
                  gpu: hardware.info.gpu_name,
                  vram: gb(hardware.info.gpu_dedicated_mb),
                })
              : "")
          : t("onboarding.setup.recommend.nothingSent")
      }
      onBack={onBack}
      hint={download}
      primary={
        <Button
          variant="primary"
          size="lg"
          disabled={!rec || busy}
          onClick={accept}
        >
          {total > 0
            ? t("onboarding.setup.recommend.accept", { size: size(total) })
            : t("onboarding.shell.continue")}
        </Button>
      }
    >
      {hardware && (
        <p className="m-0 text-small text-ink-2">
          {t(`onboarding.setup.recommend.tier.${hardware.tier}`)}
        </p>
      )}
      {rec && (
        <>
          <div className="flex flex-col gap-[2px]">
            <span className="font-medium">
              {rec.speech_size_mb > 0
                ? t("onboarding.setup.recommend.speechSize", {
                    model: rec.speech.model
                      ? speechName(rec.speech.model)
                      : t("onboarding.setup.recommend.speechDefault"),
                    size: size(rec.speech_size_mb),
                  })
                : t("onboarding.setup.recommend.speech", {
                    model: rec.speech.model
                      ? speechName(rec.speech.model)
                      : t("onboarding.setup.recommend.speechDefault"),
                  })}
            </span>
            {rec.speech.speed_check_needed && (
              <span className="text-small text-ink-2">
                {t("onboarding.setup.recommend.speedCheck")}
              </span>
            )}
          </div>

          {rec.accuracy.shown &&
            tick(
              accuracy,
              setAccuracy,
              t("onboarding.setup.recommend.accuracy", {
                size: size(rec.accuracy.size_mb),
              }),
              t("onboarding.setup.recommend.accuracyNote"),
            )}

          {!customize && (
            <div className="flex flex-col gap-[2px]">
              <span className="font-medium">
                {chosen
                  ? aiTitle(chosen)
                  : ai === "other"
                    ? t("onboarding.setup.recommend.ai.other")
                    : t("onboarding.setup.recommend.ai.none")}
              </span>
              <span className="text-small text-ink-2">
                {chosen ? aiNote(chosen) : noAiReason}
              </span>
              {chosen && (
                <span className="text-small text-ink-2">
                  {t("onboarding.setup.recommend.ai.cleanupTimed")}
                </span>
              )}
            </div>
          )}

          {customize && (
            <div
              role="radiogroup"
              aria-label={t("onboarding.setup.recommend.ai.choose")}
              className="flex flex-col gap-[8px] rounded-lg border border-line-strong px-[14px] py-[10px]"
            >
              {fitting.map((m) => aiRow(m.id, aiTitle(m), aiNote(m)))}
              {aiRow(
                "other",
                t("onboarding.setup.recommend.ai.other"),
                t("onboarding.setup.recommend.ai.otherNote"),
              )}
              {aiRow("none", t("onboarding.setup.recommend.ai.none"))}
            </div>
          )}

          {rec.privileged.shown &&
            tick(
              privileged && privilegedAllowed,
              setPrivileged,
              t("onboarding.setup.recommend.privileged"),
              privilegedAllowed
                ? t("onboarding.setup.recommend.privilegedNote")
                : t("onboarding.setup.recommend.privilegedOff"),
              !privilegedAllowed,
            )}

          {rec.dropped_for_disk.length > 0 && (
            <p className="m-0 text-small text-ink-2" role="status">
              {t("onboarding.setup.recommend.droppedForDisk")}
            </p>
          )}
          {rec.battery_note && (
            <p className="m-0 text-small text-ink-2">
              {t("onboarding.setup.recommend.battery")}
            </p>
          )}
          <p className="m-0 text-small text-ink-2">
            {t("onboarding.setup.recommend.drafts")}
          </p>
          <div>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setCustomize((c) => !c)}
              aria-expanded={customize}
            >
              {customize
                ? t("onboarding.setup.recommend.hideChoices")
                : t("onboarding.setup.recommend.customize")}
            </Button>
          </div>
        </>
      )}
    </SetupScreen>
  );
};
