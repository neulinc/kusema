import React, { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type Recommendation, type Role } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { useModelStore } from "@/stores/modelStore";
import { BUILT_IN_ID, providerLabel } from "@/lib/localProviders";
import { repoIdOf } from "@/lib/models/retired";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { Radio } from "../../ui/Radio";
import { SettingContainer } from "../../ui/SettingContainer";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { ROLES } from "../../onboarding/setup/SetupRole";

type ChangeId = "speech" | "ai" | "role" | "accuracy" | "privileged";

interface Change {
  id: ChangeId;
  label: string;
  from: string;
  to: string;
}

/**
 * Settings → General → Re-run setup: the role question and the hardware
 * check again, then a "Current → Suggested" list where each change has its
 * own tick box. Nothing changes until Apply; meetings, history, vocabulary
 * words and keys are never touched.
 */
export const RerunSetup: React.FC = () => {
  const { t } = useTranslation();
  const { settings, refreshSettings } = useSettings();
  const models = useModelStore((s) => s.models);
  const selectModel = useModelStore((s) => s.selectModel);
  const downloadModel = useModelStore((s) => s.downloadModel);
  const [open, setOpen] = useState(false);
  const [role, setRole] = useState<Role>("general");
  const [rec, setRec] = useState<Recommendation | null>(null);
  const [aiLabel, setAiLabel] = useState("");
  const [ticked, setTicked] = useState<Set<ChangeId>>(new Set());
  const [busy, setBusy] = useState(false);

  const start = () => {
    setRole(settings?.setup_role ?? "general");
    setRec(null);
    setOpen(true);
  };

  const check = async () => {
    setBusy(true);
    const language = settings?.spoken_languages?.[0] ?? "en";
    const [r, status] = await Promise.all([
      commands.getSetupRecommendation(role, language, null),
      commands.getLocalAiStatus(),
    ]);
    setAiLabel(
      status.models.find((m) => m.id === r.local_ai.model)?.label ??
        r.local_ai.model ??
        "",
    );
    setRec(r);
    setBusy(false);
  };

  // The recommendation names speech models by catalog id (the repo name
  // without "-gguf"); `selected_model` holds the full model id.
  const infoOf = (id: string | null | undefined) =>
    id
      ? (models.find((m) => m.id === id) ??
        models.find(
          (m) => !m.is_custom && repoIdOf(m)?.split("/").pop() === `${id}-gguf`,
        ))
      : undefined;
  const nameOf = (id: string | null | undefined) =>
    infoOf(id)?.name ?? id ?? "";
  const suggestedSpeech = infoOf(rec?.speech.model);
  const templateName = (id: string) =>
    t(`meetings.templates.builtIn.${id}.name`, { defaultValue: id });
  const yesNo = (on: boolean) =>
    t(on ? "settings.rerun.on" : "settings.rerun.off");

  const changes = useMemo<Change[]>(() => {
    if (!rec || !settings) return [];
    const out: Change[] = [];
    if (
      rec.speech.model &&
      (suggestedSpeech?.id ?? rec.speech.model) !== settings.selected_model
    )
      out.push({
        id: "speech",
        label: t("settings.rerun.speech"),
        from: nameOf(settings.selected_model),
        to: nameOf(rec.speech.model),
      });
    const provider = settings.post_process_provider_id ?? "";
    const aiModels = settings.post_process_models ?? {};
    const meetings = settings.meetings;
    const currentProvider = (settings.post_process_providers ?? []).find(
      (p) => p.id === provider,
    );
    const currentAi = currentProvider
      ? providerLabel(currentProvider, t)
      : provider;
    if (
      rec.local_ai.model &&
      (provider !== BUILT_IN_ID || aiModels[BUILT_IN_ID] !== rec.local_ai.model)
    )
      out.push({
        id: "ai",
        label: t("settings.rerun.ai"),
        from: `${currentAi} ${aiModels[provider] ?? ""}`.trim(),
        to: t("settings.rerun.builtIn", { model: aiLabel }),
      });
    if (meetings && rec.defaults.meeting_template !== meetings.default_template)
      out.push({
        id: "role",
        label: t("settings.rerun.template"),
        from: templateName(meetings.default_template),
        to: templateName(rec.defaults.meeting_template),
      });
    if (
      rec.accuracy.shown &&
      (meetings?.accuracy_pass ?? false) !== rec.accuracy.ticked
    )
      out.push({
        id: "accuracy",
        label: t("settings.rerun.accuracy"),
        from: yesNo(meetings?.accuracy_pass ?? false),
        to: yesNo(rec.accuracy.ticked),
      });
    if (
      rec.privileged.shown &&
      (settings.privileged_mode ?? false) !== rec.privileged.on
    )
      out.push({
        id: "privileged",
        label: t("settings.rerun.privileged"),
        from: yesNo(settings.privileged_mode ?? false),
        to: yesNo(rec.privileged.on),
      });
    return out;
  }, [rec, settings, models, aiLabel, suggestedSpeech, t]);

  // Everything ticked by default except the meeting template (a choice the
  // user may have made on purpose).
  React.useEffect(() => {
    setTicked(new Set(changes.map((c) => c.id).filter((id) => id !== "role")));
  }, [changes]);

  const apply = async () => {
    if (!rec) return;
    setBusy(true);
    const has = (id: ChangeId) => ticked.has(id);
    const localModel = has("ai") ? rec.local_ai.model : null;
    await commands.applySetupChoices({
      role,
      role_defaults: has("role"),
      accuracy: has("accuracy") ? rec.accuracy.ticked : null,
      local_ai_model: localModel,
      privileged: has("privileged") ? rec.privileged.on : null,
      ai_cleanup: null,
    });
    if (localModel || (has("accuracy") && rec.accuracy.ticked))
      commands.approveSetupDownloads(null, localModel).catch(console.error);
    const speech = has("speech") ? suggestedSpeech : undefined;
    if (speech) {
      const id = speech.id;
      if (speech.is_downloaded) await selectModel(id);
      else void downloadModel(id).then((ok) => ok && selectModel(id));
    }
    await refreshSettings();
    setBusy(false);
    setOpen(false);
  };

  return (
    <SettingsGroup title={t("settings.rerun.group")}>
      <SettingContainer
        title={t("settings.rerun.title")}
        description={t("settings.rerun.description")}
        descriptionMode="tooltip"
        layout="horizontal"
        grouped={true}
      >
        <Button variant="secondary" size="sm" onClick={start}>
          {t("settings.rerun.button")}
        </Button>
      </SettingContainer>
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title={t("settings.rerun.title")}
        closeLabel={t("settings.rerun.cancel")}
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setOpen(false)}>
              {t("settings.rerun.cancel")}
            </Button>
            {rec ? (
              <Button
                variant="primary"
                disabled={busy || ticked.size === 0}
                onClick={apply}
              >
                {t("settings.rerun.apply")}
              </Button>
            ) : (
              <Button variant="primary" disabled={busy} onClick={check}>
                {t("settings.rerun.check")}
              </Button>
            )}
          </div>
        }
      >
        {!rec ? (
          <div
            role="radiogroup"
            aria-label={t("onboarding.setup.role.title")}
            className="flex flex-col gap-2"
          >
            <p className="m-0 font-medium">
              {t("onboarding.setup.role.title")}
            </p>
            {ROLES.map((r) => (
              <button
                key={r}
                type="button"
                role="radio"
                aria-checked={role === r}
                onClick={() => setRole(r)}
                className="flex cursor-pointer items-center gap-2 text-start focus:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              >
                <Radio checked={role === r} />
                {t(`onboarding.setup.role.${r}.name`)}
              </button>
            ))}
          </div>
        ) : changes.length === 0 ? (
          <p className="m-0" role="status">
            {t("settings.rerun.nothing")}
          </p>
        ) : (
          <div className="flex flex-col gap-2">
            <p className="m-0 font-medium">{t("settings.rerun.changes")}</p>
            {changes.map((c) => (
              <label
                key={c.id}
                className="flex cursor-pointer items-start gap-2 text-sm"
              >
                <input
                  type="checkbox"
                  className="mt-[3px] size-[16px] shrink-0 accent-background-ui"
                  checked={ticked.has(c.id)}
                  onChange={(ev) => {
                    const next = new Set(ticked);
                    if (ev.target.checked) next.add(c.id);
                    else next.delete(c.id);
                    setTicked(next);
                  }}
                />
                <span>
                  <span className="font-medium">{c.label}</span>{" "}
                  <span className="text-ink-2">
                    {t("settings.rerun.fromTo", { from: c.from, to: c.to })}
                  </span>
                </span>
              </label>
            ))}
            <p className="m-0 text-sm text-ink-2">
              {t("settings.rerun.untouched")}
            </p>
          </div>
        )}
      </Dialog>
    </SettingsGroup>
  );
};
