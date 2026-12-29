import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  commands,
  type CustomTemplate,
  type MeetingOptions,
  type MeetingSettings,
} from "@/bindings";
import { useAdminPolicy } from "@/lib/cloudProviders";
import { useSettings } from "@/hooks/useSettings";
import { useSettingsMode } from "@/hooks/useSettingsMode";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Dropdown } from "../ui/Dropdown";
import { Input } from "../ui/Input";
import { SettingContainer } from "../ui/SettingContainer";
import { SettingsGroup } from "../ui/SettingsGroup";
import { Textarea } from "../ui/Textarea";
import { ToggleSwitch } from "../ui/ToggleSwitch";
import { templateOptions } from "./MeetingAssist";
import { providerLabel } from "@/lib/localProviders";

const SAME_AS_DICTATION = "__dictation__";
const AUTOMATIC = "__auto__";
const CONTEXT_CHOICES = [2048, 4096, 8192, 16384, 32768, 131072];
const BILLING_CHOICES = [0, 6, 15];

/** The editor for one template the user writes. */
const TemplateEditor: React.FC<{
  template: CustomTemplate | null;
  onClose: (saved: boolean) => void;
}> = ({ template, onClose }) => {
  const { t } = useTranslation();
  const [name, setName] = useState("");
  const [sections, setSections] = useState("");
  const [instructions, setInstructions] = useState("");

  useEffect(() => {
    setName(template?.name ?? "");
    setSections(template?.sections.join("\n") ?? "");
    setInstructions(template?.instructions ?? "");
  }, [template]);

  const save = async () => {
    const r = await commands.saveNoteTemplate({
      id: template?.id ?? 0,
      name,
      sections: sections.split("\n"),
      instructions,
    });
    if (r.status === "error") {
      toast.error(r.error);
      return;
    }
    onClose(true);
  };

  return (
    <Dialog
      open={template != null}
      onOpenChange={(open) => !open && onClose(false)}
      title={
        template?.id
          ? t("meetings.templates.editor.editTitle")
          : t("meetings.templates.editor.newTitle")
      }
      closeLabel={t("meetings.consent.cancel")}
      footer={
        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={() => onClose(false)}>
            {t("meetings.consent.cancel")}
          </Button>
          <Button onClick={() => void save()}>
            {t("meetings.detail.save")}
          </Button>
        </div>
      }
    >
      <div className="space-y-3 text-sm">
        <label className="block space-y-1">
          <span className="text-ink-3">
            {t("meetings.templates.editor.name")}
          </span>
          <Input
            className="w-full"
            value={name}
            maxLength={80}
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        <label className="block space-y-1">
          <span className="text-ink-3">
            {t("meetings.templates.editor.sections")}
          </span>
          <Textarea
            className="w-full min-h-28"
            value={sections}
            placeholder={t("meetings.templates.editor.sectionsPlaceholder")}
            onChange={(e) => setSections(e.target.value)}
          />
        </label>
        <label className="block space-y-1">
          <span className="text-ink-3">
            {t("meetings.templates.editor.instructions")}
          </span>
          <Textarea
            className="w-full min-h-28"
            value={instructions}
            maxLength={4000}
            placeholder={t("meetings.templates.editor.instructionsPlaceholder")}
            onChange={(e) => setInstructions(e.target.value)}
          />
        </label>
        <p className="text-xs text-ink-3">
          {t("meetings.templates.editor.stored")}
        </p>
      </div>
    </Dialog>
  );
};

/** Meetings settings: speech model, accuracy pass, AI, templates. */
export const MeetingSettingsPanel: React.FC<{ onChanged?: () => void }> = ({
  onChanged,
}) => {
  const { t } = useTranslation();
  const policy = useAdminPolicy();
  const { getSetting } = useSettings();
  const { advanced } = useSettingsMode();
  const [options, setOptions] = useState<MeetingOptions | null>(null);
  const [editing, setEditing] = useState<CustomTemplate | null>(null);

  const load = useCallback(async () => {
    const r = await commands.getMeetingOptions();
    if (r.status === "ok") setOptions(r.data);
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  if (!options) return null;
  const s = options.settings;

  const change = async (next: Partial<MeetingSettings>) => {
    const r = await commands.changeMeetingSettings({ ...s, ...next });
    if (r.status === "error") toast.error(r.error);
    await load();
    onChanged?.();
  };

  const dictationModel = options.models.find(
    (m) => m.id === options.dictation_model,
  );
  const modelOptions = [
    {
      value: SAME_AS_DICTATION,
      label:
        (dictationModel?.name ?? options.dictation_model)
          ? t("meetings.settings.model.sameAsDictation", {
              model: dictationModel?.name ?? options.dictation_model,
            })
          : t("meetings.settings.model.sameAsDictationNoModel"),
    },
    ...options.models.map((m) => ({ value: m.id, label: m.name })),
  ];

  const accuracyModel = options.accuracy_model;
  const accuracyOptions = [
    {
      value: AUTOMATIC,
      label: options.accuracy_default
        ? t("meetings.settings.accuracy.autoOn")
        : t("meetings.settings.accuracy.autoOff"),
    },
    { value: "on", label: t("meetings.settings.accuracy.on") },
    { value: "off", label: t("meetings.settings.accuracy.off") },
  ];
  const hw = options.hardware;
  const hardware = t("meetings.settings.accuracy.hardware", {
    memory: Math.round(hw.memory_gb),
    cores: hw.logical_cores,
    gpu:
      hw.gpu_memory_mb != null && hw.gpu_memory_mb > 0
        ? t("meetings.settings.accuracy.gpu", {
            memory: (hw.gpu_memory_mb / 1024).toFixed(1),
          })
        : t("meetings.settings.accuracy.noGpu"),
  });

  type Provider = { id: string; label: string };
  const providers = (
    (getSetting("post_process_providers") as Provider[] | undefined) ?? []
  ).filter((p) => !policy.hidden_providers.includes(p.id.toLowerCase()));
  const providerOptions = [
    { value: AUTOMATIC, label: t("meetings.settings.ai.automatic") },
    ...providers.map((p) => ({ value: p.id, label: providerLabel(p, t) })),
  ];

  const billingOptions = BILLING_CHOICES.map((m) => ({
    value: String(m),
    label: t(`meetings.settings.billing.choice${m}`),
  }));

  const deleteTemplate = async (id: number) => {
    const r = await commands.deleteNoteTemplate(id);
    if (r.status === "error") toast.error(r.error);
    await load();
    onChanged?.();
  };

  // Simple shows the template, accuracy pass and billing; the finer items
  // appear too once the user has changed them (Advanced shows all).
  const show = {
    model: advanced || s.model != null,
    translate: advanced || s.translate_to_english,
    ai: advanced || s.ai_provider_id != null,
    context: advanced || s.local_context_tokens !== 4096,
  };

  return (
    <SettingsGroup title={t("meetings.settings.title")}>
      {show.model && (
        <SettingContainer
          title={t("meetings.settings.model.label")}
          description={t("meetings.settings.model.description")}
          descriptionMode="inline"
          layout="stacked"
          grouped
        >
          <Dropdown
            options={modelOptions}
            selectedValue={s.model ?? SAME_AS_DICTATION}
            onSelect={(v) =>
              void change({ model: v === SAME_AS_DICTATION ? null : v })
            }
          />
        </SettingContainer>
      )}
      {show.translate && (
        <ToggleSwitch
          label={t("meetings.settings.translate.label")}
          description={t("meetings.settings.translate.description")}
          descriptionMode="inline"
          grouped
          checked={s.translate_to_english}
          onChange={(on) => void change({ translate_to_english: on })}
        />
      )}
      <SettingContainer
        title={t("meetings.settings.accuracy.label")}
        description={t("meetings.settings.accuracy.description", {
          model: accuracyModel?.name ?? s.accuracy_model,
          size: accuracyModel?.size_mb ?? 0,
        })}
        descriptionMode="inline"
        layout="stacked"
        grouped
      >
        <div className="space-y-1">
          <Dropdown
            options={accuracyOptions}
            selectedValue={
              s.accuracy_pass == null
                ? AUTOMATIC
                : s.accuracy_pass
                  ? "on"
                  : "off"
            }
            onSelect={(v) =>
              void change({
                accuracy_pass: v === AUTOMATIC ? null : v === "on",
              })
            }
          />
          <p className="text-xs text-ink-3">{hardware}</p>
          {accuracyModel && !accuracyModel.downloaded && (
            <p className="text-xs text-ink-3">
              {t("meetings.settings.accuracy.askFirst", {
                size: accuracyModel.size_mb,
              })}
            </p>
          )}
        </div>
      </SettingContainer>
      {show.ai && (
        <SettingContainer
          title={t("meetings.settings.ai.label")}
          description={
            options.local_ai_only_policy
              ? t("meetings.settings.ai.policy")
              : t("meetings.settings.ai.description")
          }
          descriptionMode="inline"
          layout="stacked"
          grouped
        >
          <div className="flex flex-wrap gap-2">
            <Dropdown
              options={providerOptions}
              selectedValue={s.ai_provider_id ?? AUTOMATIC}
              onSelect={(v) =>
                void change({ ai_provider_id: v === AUTOMATIC ? null : v })
              }
            />
            {s.ai_provider_id && (
              <Input
                variant="compact"
                aria-label={t("meetings.settings.ai.model")}
                placeholder={t("meetings.settings.ai.model")}
                defaultValue={s.ai_model ?? ""}
                onBlur={(e) => {
                  const v = e.target.value.trim();
                  if (v !== (s.ai_model ?? "")) {
                    void change({ ai_model: v || null });
                  }
                }}
              />
            )}
          </div>
        </SettingContainer>
      )}
      {show.context && (
        <SettingContainer
          title={t("meetings.settings.context.label")}
          description={t("meetings.settings.context.description")}
          descriptionMode="inline"
          layout="stacked"
          grouped
        >
          <Dropdown
            options={CONTEXT_CHOICES.map((n) => ({
              value: String(n),
              label: t("meetings.settings.context.tokens", {
                formatted: n.toLocaleString(),
              }),
            }))}
            selectedValue={String(s.local_context_tokens)}
            onSelect={(v) => void change({ local_context_tokens: Number(v) })}
          />
        </SettingContainer>
      )}
      <SettingContainer
        title={t("meetings.settings.template.label")}
        description={t("meetings.settings.template.description")}
        descriptionMode="inline"
        layout="stacked"
        grouped
      >
        <Dropdown
          options={templateOptions(options.templates, t)}
          selectedValue={s.default_template}
          onSelect={(v) => void change({ default_template: v })}
        />
      </SettingContainer>
      <SettingContainer
        title={t("meetings.settings.billing.label")}
        description={t("meetings.settings.billing.description")}
        descriptionMode="inline"
        layout="stacked"
        grouped
      >
        <Dropdown
          options={billingOptions}
          selectedValue={String(
            BILLING_CHOICES.includes(s.billing_increment_minutes)
              ? s.billing_increment_minutes
              : 6,
          )}
          onSelect={(v) =>
            void change({ billing_increment_minutes: Number(v) })
          }
        />
      </SettingContainer>
      <div className="px-4 space-y-2">
        <p className="text-sm font-medium">
          {t("meetings.templates.custom.title")}
        </p>
        {options.templates.custom.length === 0 ? (
          <p className="text-xs text-ink-3">
            {t("meetings.templates.custom.empty")}
          </p>
        ) : (
          <ul className="divide-y divide-line rounded-lg border border-line">
            {options.templates.custom.map((c) => (
              <li key={c.id} className="flex items-center gap-2 px-3 py-2">
                <span className="flex-1 text-sm truncate">{c.name}</span>
                <Button size="sm" variant="ghost" onClick={() => setEditing(c)}>
                  {t("meetings.templates.custom.edit")}
                </Button>
                <Button
                  size="sm"
                  variant="danger-ghost"
                  onClick={() => void deleteTemplate(c.id)}
                >
                  {t("meetings.templates.custom.delete")}
                </Button>
              </li>
            ))}
          </ul>
        )}
        <Button
          size="sm"
          variant="secondary"
          onClick={() =>
            setEditing({ id: 0, name: "", sections: [], instructions: "" })
          }
        >
          {t("meetings.templates.custom.new")}
        </Button>
      </div>
      <TemplateEditor
        template={editing}
        onClose={(saved) => {
          setEditing(null);
          if (saved) {
            void load();
            onChanged?.();
          }
        }}
      />
    </SettingsGroup>
  );
};
