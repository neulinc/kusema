import React, { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { save } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useTranslation } from "react-i18next";
import ReactMarkdown from "react-markdown";
import { toast } from "sonner";
import { Microphone, Xmark } from "iconoir-react";
import {
  commands,
  type AccuracyEvent,
  type AiPlan,
  type AiTask,
  type ExportLabels,
  type Meeting,
  type MeetingExportFormat,
  type MeetingQuestion,
  type MeetingSpeaker,
  type NoteTemplates,
  type NotesEvent,
  type NotesProgress,
} from "@/bindings";
import { useAdminPolicy } from "@/lib/cloudProviders";
import { copyToClipboard } from "../settings/history/clipboard";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Dropdown } from "../ui/Dropdown";
import { Input } from "../ui/Input";
import { SettingsGroup } from "../ui/SettingsGroup";
import { Spinner } from "../ui/Spinner";
import { Switch } from "../ui/Switch";
import { Textarea } from "../ui/Textarea";
import { formatDuration } from "./useMeeting";

type Translate = (key: string, options?: Record<string, unknown>) => string;

/** Template choices: built-ins first, then the user's own. */
export const templateOptions = (templates: NoteTemplates, t: Translate) => [
  ...templates.built_in.map((id) => ({
    value: id,
    label: t(`meetings.templates.builtIn.${id}.name`),
    description: t(`meetings.templates.builtIn.${id}.description`),
  })),
  ...templates.custom.map((c) => ({
    value: `custom:${c.id}`,
    label: c.name,
  })),
];

/** AI output is shown as text: no links or pictures from it. */
const AiMarkdown: React.FC<{ markdown: string }> = ({ markdown }) => (
  <div className="space-y-2 text-sm leading-relaxed select-text [&_h1]:text-base [&_h1]:font-semibold [&_h2]:text-sm [&_h2]:font-semibold [&_h2]:mt-3 [&_h3]:font-medium [&_ul]:list-disc [&_ul]:ps-5 [&_ol]:list-decimal [&_ol]:ps-5 [&_li]:my-0.5 [&_strong]:font-semibold">
    <ReactMarkdown
      allowedElements={[
        "p",
        "h1",
        "h2",
        "h3",
        "h4",
        "ul",
        "ol",
        "li",
        "strong",
        "em",
        "br",
        "blockquote",
        "code",
        "hr",
      ]}
      unwrapDisallowed
    >
      {markdown}
    </ReactMarkdown>
  </div>
);

/**
 * Plans an AI request: local AI goes ahead; a cloud provider shows what
 * will be sent first; no AI says how to set one up.
 */
export const useAiGate = (meetingId: number) => {
  const { t } = useTranslation();
  const [pending, setPending] = useState<{
    plan: AiPlan;
    run: (confirmed: boolean) => void;
  } | null>(null);
  const [missing, setMissing] = useState<AiPlan | null>(null);

  const request = useCallback(
    async (task: AiTask, run: (confirmed: boolean) => void) => {
      setMissing(null);
      const plan = await commands.getMeetingAiPlan(meetingId, task);
      if (plan.status === "error") {
        toast.error(plan.error);
        return;
      }
      switch (plan.data.status) {
        case "ready":
          run(false);
          break;
        case "needs_confirmation":
          setPending({ plan: plan.data, run });
          break;
        default:
          setMissing(plan.data);
      }
    },
    [meetingId],
  );

  const dialog = (
    <Dialog
      open={pending != null}
      onOpenChange={(open) => !open && setPending(null)}
      title={t("meetings.ai.cloud.title")}
      closeLabel={t("meetings.consent.cancel")}
      footer={
        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={() => setPending(null)}>
            {t("meetings.consent.cancel")}
          </Button>
          <Button
            onClick={() => {
              const p = pending;
              setPending(null);
              p?.run(true);
            }}
          >
            {t("meetings.ai.cloud.send")}
          </Button>
        </div>
      }
    >
      {pending && (
        <div className="space-y-3 text-sm text-ink-2">
          <p>
            {t("meetings.ai.cloud.description", {
              provider: pending.plan.provider ?? "",
              host: pending.plan.host ?? "",
            })}
          </p>
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 rounded-lg border border-line bg-surface px-3 py-2">
            <dt className="text-ink-3">{t("meetings.ai.cloud.meeting")}</dt>
            <dd className="text-text">{pending.plan.meeting_title}</dd>
            <dt className="text-ink-3">{t("meetings.ai.cloud.size")}</dt>
            <dd className="text-text">
              {t("meetings.ai.cloud.characters", {
                chars: pending.plan.chars.toLocaleString(),
              })}
            </dd>
            <dt className="text-ink-3">{t("meetings.ai.cloud.destination")}</dt>
            <dd className="text-text">
              {pending.plan.host}
              {pending.plan.model ? ` · ${pending.plan.model}` : ""}
            </dd>
          </dl>
          <p className="text-xs text-ink-3">{t("meetings.ai.cloud.ledger")}</p>
        </div>
      )}
    </Dialog>
  );

  const notice = missing && (
    <Alert variant="info">
      <div className="space-y-2">
        <p>
          {missing.status === "no_local_ai"
            ? t(`meetings.ai.noLocal.${missing.local_reason ?? "meeting"}`)
            : t("meetings.ai.notSetUp")}
        </p>
        <Button
          size="sm"
          variant="secondary"
          onClick={() => void commands.openSetupPage("assistant")}
        >
          {t("meetings.ai.setUp")}
        </Button>
      </div>
    </Alert>
  );

  return { request, dialog, notice };
};

const progressText = (p: NotesProgress | null, t: Translate) => {
  if (!p) return t("meetings.ai.progress.starting");
  switch (p.stage) {
    case "reading":
      return t("meetings.ai.progress.reading", {
        done: p.done + 1,
        total: p.total,
      });
    case "merging":
      return t("meetings.ai.progress.merging");
    default:
      return t("meetings.ai.progress.writing");
  }
};

/** The AI's notes: template, generate, read and edit. */
export const AiNotesPanel: React.FC<{
  meeting: Meeting;
  templates: NoteTemplates;
  defaultTemplate: string;
  running: boolean;
  onChanged: () => void;
}> = ({ meeting, templates, defaultTemplate, running, onChanged }) => {
  const { t } = useTranslation();
  const gate = useAiGate(meeting.id);
  const [progress, setProgress] = useState<NotesProgress | null>(null);
  const [busy, setBusy] = useState(running);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(meeting.ai_notes);
  const [matter, setMatter] = useState(meeting.matter);
  const template = meeting.template_id || defaultTemplate;

  useEffect(() => setBusy(running), [running]);
  useEffect(() => setMatter(meeting.matter), [meeting.id, meeting.matter]);

  useEffect(() => {
    const off = listen<NotesEvent>("meeting-notes", (e) => {
      if (e.payload.meeting_id !== meeting.id) return;
      if (e.payload.done) {
        setBusy(false);
        setProgress(null);
        if (e.payload.error) {
          toast.error(t("meetings.ai.failed", { error: e.payload.error }));
        }
        onChanged();
      } else {
        setBusy(true);
        setProgress(e.payload.progress);
      }
    });
    return () => {
      void off.then((fn) => fn());
    };
  }, [meeting.id, onChanged, t]);

  const generate = () =>
    void gate.request("notes", (confirmed) => {
      setBusy(true);
      setProgress(null);
      void commands
        .generateMeetingNotes(meeting.id, template, confirmed)
        .then((r) => {
          if (r.status === "error") {
            setBusy(false);
            toast.error(r.error);
          }
        });
    });

  const saveEdit = async () => {
    const r = await commands.editMeetingAiNotes(meeting.id, draft);
    if (r.status === "error") toast.error(r.error);
    setEditing(false);
    onChanged();
  };

  const saveMatter = async (value: string) => {
    if (value === meeting.matter) return;
    const r = await commands.setMeetingMatter(meeting.id, value);
    if (r.status === "error") toast.error(r.error);
    onChanged();
  };

  return (
    <SettingsGroup title={t("meetings.ai.title")}>
      <div className="px-4 py-3 space-y-3">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm text-ink-2">
            {t("meetings.ai.template")}
          </span>
          <Dropdown
            options={templateOptions(templates, t)}
            selectedValue={template}
            disabled={busy}
            onSelect={(v) =>
              void commands.setMeetingTemplate(meeting.id, v).then((r) => {
                if (r.status === "error") toast.error(r.error);
                onChanged();
              })
            }
          />
          <div className="flex-1" />
          <Button size="sm" disabled={busy} onClick={generate}>
            {meeting.ai_notes
              ? t("meetings.ai.regenerate")
              : t("meetings.ai.generate")}
          </Button>
        </div>
        {template === "billable_time" && (
          <label className="flex items-center gap-2 text-sm text-ink-2">
            <span className="shrink-0">{t("meetings.ai.matter")}</span>
            <Input
              variant="compact"
              className="flex-1"
              value={matter}
              placeholder={t("meetings.ai.matterPlaceholder")}
              onChange={(e) => setMatter(e.target.value)}
              onBlur={() => void saveMatter(matter)}
            />
          </label>
        )}
        {gate.notice}
        {busy && (
          <p
            className="flex items-center gap-2 text-sm text-ink-2"
            role="status"
          >
            <Spinner className="h-4 w-4" />
            {progressText(progress, t)}
          </p>
        )}
        {!busy && !meeting.ai_notes && (
          <p className="text-sm text-ink-3">{t("meetings.ai.empty")}</p>
        )}
        {meeting.ai_notes && !busy && (
          <>
            {editing ? (
              <div className="space-y-2">
                <Textarea
                  aria-label={t("meetings.ai.title")}
                  className="w-full min-h-64 font-mono text-xs select-text"
                  value={draft}
                  onChange={(e) => setDraft(e.target.value)}
                />
                <div className="flex justify-end gap-2">
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => setEditing(false)}
                  >
                    {t("meetings.consent.cancel")}
                  </Button>
                  <Button size="sm" onClick={() => void saveEdit()}>
                    {t("meetings.detail.save")}
                  </Button>
                </div>
              </div>
            ) : (
              <>
                <AiMarkdown markdown={meeting.ai_notes} />
                <div className="flex items-center gap-2 pt-1">
                  <p className="flex-1 text-xs text-ink-3">
                    {t("meetings.ai.review")}
                  </p>
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => {
                      setDraft(meeting.ai_notes);
                      setEditing(true);
                    }}
                  >
                    {t("meetings.ai.edit")}
                  </Button>
                </div>
              </>
            )}
          </>
        )}
      </div>
      {gate.dialog}
    </SettingsGroup>
  );
};

/** Ask about this meeting, typed or spoken. */
export const QuestionsPanel: React.FC<{ meeting: Meeting }> = ({ meeting }) => {
  const { t } = useTranslation();
  const gate = useAiGate(meeting.id);
  const [questions, setQuestions] = useState<MeetingQuestion[]>([]);
  const [question, setQuestion] = useState("");
  const [asking, setAsking] = useState(false);
  const [listening, setListening] = useState(false);
  const [hearing, setHearing] = useState(false);

  const load = useCallback(async () => {
    const r = await commands.listMeetingQuestions(meeting.id);
    if (r.status === "ok") setQuestions(r.data);
  }, [meeting.id]);

  useEffect(() => {
    void load();
  }, [load]);

  // Don't leave the microphone open when the page closes.
  const listeningRef = useRef(false);
  listeningRef.current = listening;
  useEffect(
    () => () => {
      if (listeningRef.current) void commands.stopMeetingVoiceQuestion(true);
    },
    [],
  );

  const ask = (text: string) => {
    const q = text.trim();
    if (!q) return;
    void gate.request("question", (confirmed) => {
      setAsking(true);
      void commands.askAboutMeeting(meeting.id, q, confirmed).then((r) => {
        setAsking(false);
        if (r.status === "error") {
          toast.error(t("meetings.ai.failed", { error: r.error }));
        } else {
          setQuestion("");
          setQuestions((list) => [...list, r.data]);
        }
      });
    });
  };

  const toggleVoice = async () => {
    if (!listening) {
      const r = await commands.startMeetingVoiceQuestion();
      if (r.status === "error") {
        toast.error(t("meetings.questions.voiceFailed", { error: r.error }));
      } else {
        setListening(true);
      }
      return;
    }
    setListening(false);
    setHearing(true);
    const r = await commands.stopMeetingVoiceQuestion(false);
    setHearing(false);
    if (r.status === "error") {
      toast.error(t("meetings.questions.voiceFailed", { error: r.error }));
    } else if (r.data) {
      setQuestion(r.data);
      ask(r.data);
    }
  };

  const clear = async () => {
    const r = await commands.clearMeetingQuestions(meeting.id);
    if (r.status === "error") toast.error(r.error);
    setQuestions([]);
  };

  return (
    <SettingsGroup title={t("meetings.questions.title")}>
      <div className="px-4 py-3 space-y-3">
        {questions.length > 0 && (
          <ul className="space-y-3">
            {questions.map((q) => (
              <li key={q.id} className="space-y-1">
                <p className="text-sm font-medium select-text">{q.question}</p>
                <AiMarkdown markdown={q.answer} />
                {!q.complete && (
                  <p className="text-xs text-ink-3">
                    {t("meetings.questions.fromExcerpts")}
                  </p>
                )}
              </li>
            ))}
          </ul>
        )}
        {gate.notice}
        <form
          className="flex items-center gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            ask(question);
          }}
        >
          <Input
            className="flex-1"
            aria-label={t("meetings.questions.placeholder")}
            placeholder={
              listening
                ? t("meetings.questions.listening")
                : t("meetings.questions.placeholder")
            }
            value={question}
            disabled={asking || listening || hearing}
            onChange={(e) => setQuestion(e.target.value)}
          />
          <button
            type="button"
            className={`p-2 rounded-lg border cursor-pointer ${
              listening
                ? "border-error text-error"
                : "border-line-strong text-ink-2 hover:text-text"
            }`}
            title={
              listening
                ? t("meetings.questions.stopVoice")
                : t("meetings.questions.voice")
            }
            aria-label={
              listening
                ? t("meetings.questions.stopVoice")
                : t("meetings.questions.voice")
            }
            aria-pressed={listening}
            disabled={asking || hearing}
            onClick={() => void toggleVoice()}
          >
            <Microphone width={16} height={16} />
          </button>
          <Button
            type="submit"
            size="sm"
            disabled={asking || listening || hearing || !question.trim()}
          >
            {t("meetings.questions.ask")}
          </Button>
        </form>
        {(asking || hearing) && (
          <p
            className="flex items-center gap-2 text-sm text-ink-2"
            role="status"
          >
            <Spinner className="h-4 w-4" />
            {hearing
              ? t("meetings.questions.transcribing")
              : t("meetings.questions.thinking")}
          </p>
        )}
        {questions.length > 0 && (
          <Button size="sm" variant="ghost" onClick={() => void clear()}>
            {t("meetings.questions.clear")}
          </Button>
        )}
      </div>
      {gate.dialog}
    </SettingsGroup>
  );
};

/** Where to get Kutuma, Neulinc's file transfer app. */
export const KUTUMA_URL = "https://neulinc.com/kutuma/";

const safeFileName = (title: string) =>
  title
    .replace(/[\\/:*?"<>|]+/g, " ")
    .replace(/\s+/g, " ")
    .trim() || "meeting";

/** Export, copy and the follow-up email. */
export const SharePanel: React.FC<{ meeting: Meeting }> = ({ meeting }) => {
  const { t, i18n } = useTranslation();
  const gate = useAiGate(meeting.id);
  const [withTranscript, setWithTranscript] = useState(false);
  const [drafting, setDrafting] = useState(false);
  const [email, setEmail] = useState<{ subject: string; body: string } | null>(
    null,
  );
  const policy = useAdminPolicy();
  // "Send with Kutuma": the warning (with the format), or "not installed".
  const [kutuma, setKutuma] = useState<"warning" | "missing" | null>(null);
  const [kutumaFormat, setKutumaFormat] = useState<MeetingExportFormat>("docx");
  const [sendingKutuma, setSendingKutuma] = useState(false);

  const labels = (): ExportLabels => ({
    subtitle: `${new Intl.DateTimeFormat(i18n.language, {
      dateStyle: "long",
      timeStyle: "short",
    }).format(
      new Date(meeting.started_at),
    )} · ${formatDuration(meeting.duration_ms, t)}`,
    notes: t("meetings.share.headings.notes"),
    my_notes: t("meetings.share.headings.myNotes"),
    transcript: t("meetings.share.headings.transcript"),
  });

  const exportAs = async (format: MeetingExportFormat) => {
    const ext = format === "docx" ? "docx" : "md";
    const path = await save({
      defaultPath: `${safeFileName(meeting.title)}.${ext}`,
      filters: [
        {
          name:
            format === "docx"
              ? t("meetings.share.word")
              : t("meetings.share.markdown"),
          extensions: [ext],
        },
      ],
    });
    if (!path) return;
    const r = await commands.exportMeeting(
      meeting.id,
      format,
      withTranscript,
      labels(),
      path,
    );
    if (r.status === "error") toast.error(r.error);
    else toast.success(t("meetings.share.exported"));
  };

  /** Checks for Kutuma first: if it's missing, nothing is exported. */
  const startKutuma = async () => {
    const availability = await commands.kutumaAvailability();
    if (availability === "available") {
      setKutumaFormat("docx");
      setKutuma("warning");
    } else if (availability === "not_installed") {
      setKutuma("missing");
    } else {
      toast.error(t("meetings.kutuma.turnedOff"));
    }
  };

  /** After the warning: exports to the outbox and opens Kutuma with it. */
  const sendKutuma = async () => {
    setSendingKutuma(true);
    const r = await commands.sendMeetingWithKutuma(
      meeting.id,
      kutumaFormat,
      withTranscript,
      labels(),
      true,
    );
    setSendingKutuma(false);
    setKutuma(null);
    if (r.status === "error") toast.error(r.error);
    else if (r.data === "opened") toast.success(t("meetings.kutuma.opened"));
    else if (r.data === "not_installed") setKutuma("missing");
    else if (r.data === "turned_off")
      toast.error(t("meetings.kutuma.turnedOff"));
  };

  const copy = async () => {
    const r = await commands.meetingAsMarkdown(
      meeting.id,
      withTranscript,
      labels(),
    );
    if (r.status === "error") {
      toast.error(r.error);
      return;
    }
    if (await copyToClipboard(r.data))
      toast.success(t("meetings.share.copied"));
    else toast.error(t("meetings.share.copyFailed"));
  };

  const draftEmail = () =>
    void gate.request("email", (confirmed) => {
      setDrafting(true);
      void commands.draftMeetingEmail(meeting.id, confirmed).then((r) => {
        setDrafting(false);
        if (r.status === "error") {
          toast.error(t("meetings.ai.failed", { error: r.error }));
        } else {
          setEmail(r.data);
        }
      });
    });

  const openEmail = async () => {
    if (!email) return;
    const r = await commands.openMeetingEmail(email.subject, email.body);
    if (r.status === "error") toast.error(r.error);
    else if (r.data) toast.info(t("meetings.email.shortened"));
  };

  const copyEmail = async () => {
    if (!email) return;
    const text = `${email.subject}\n\n${email.body}`;
    if (await copyToClipboard(text)) toast.success(t("meetings.share.copied"));
    else toast.error(t("meetings.share.copyFailed"));
  };

  return (
    <SettingsGroup title={t("meetings.share.title")}>
      <div className="px-4 py-3 space-y-3">
        <label className="flex items-center gap-2 text-sm text-ink-2">
          <Switch
            checked={withTranscript}
            onChange={setWithTranscript}
            ariaLabel={t("meetings.share.includeTranscript")}
          />
          {t("meetings.share.includeTranscript")}
        </label>
        <div className="flex flex-wrap gap-2">
          <Button
            size="sm"
            variant="secondary"
            onClick={() => void exportAs("docx")}
          >
            {t("meetings.share.exportWord")}
          </Button>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => void exportAs("markdown")}
          >
            {t("meetings.share.exportMarkdown")}
          </Button>
          <Button size="sm" variant="secondary" onClick={() => void copy()}>
            {t("meetings.share.copy")}
          </Button>
          {!policy.disable_kutuma_send && (
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void startKutuma()}
            >
              {t("meetings.kutuma.send")}
            </Button>
          )}
          <Button
            size="sm"
            variant="secondary"
            disabled={drafting || !meeting.ai_notes}
            title={
              meeting.ai_notes ? undefined : t("meetings.email.needsNotes")
            }
            onClick={draftEmail}
          >
            {t("meetings.email.draft")}
          </Button>
        </div>
        {!meeting.ai_notes && (
          <p className="text-xs text-ink-3">{t("meetings.email.needsNotes")}</p>
        )}
        {gate.notice}
        {drafting && (
          <p
            className="flex items-center gap-2 text-sm text-ink-2"
            role="status"
          >
            <Spinner className="h-4 w-4" />
            {t("meetings.email.drafting")}
          </p>
        )}
      </div>
      {gate.dialog}
      <Dialog
        open={kutuma === "warning"}
        onOpenChange={(open) => !open && !sendingKutuma && setKutuma(null)}
        title={t("meetings.kutuma.warningTitle")}
        closeLabel={t("meetings.kutuma.cancel")}
        footer={
          <div className="flex flex-wrap justify-end gap-2">
            <Button
              variant="secondary"
              disabled={sendingKutuma}
              onClick={() => setKutuma(null)}
            >
              {t("meetings.kutuma.cancel")}
            </Button>
            <Button disabled={sendingKutuma} onClick={() => void sendKutuma()}>
              {t("meetings.kutuma.continue")}
            </Button>
          </div>
        }
      >
        <div className="space-y-3 text-sm">
          <p className="m-0">{t("meetings.kutuma.warning")}</p>
          <fieldset className="space-y-1.5">
            <legend className="mb-1 text-ink-3">
              {t("meetings.kutuma.format")}
            </legend>
            {(["docx", "markdown"] as const).map((format) => (
              <label key={format} className="flex items-center gap-2">
                <input
                  type="radio"
                  name="kutuma-format"
                  value={format}
                  checked={kutumaFormat === format}
                  onChange={() => setKutumaFormat(format)}
                />
                {format === "docx"
                  ? t("meetings.share.word")
                  : t("meetings.share.markdown")}
              </label>
            ))}
          </fieldset>
        </div>
      </Dialog>
      <Dialog
        open={kutuma === "missing"}
        onOpenChange={(open) => !open && setKutuma(null)}
        title={t("meetings.kutuma.missingTitle")}
        closeLabel={t("common.close")}
        footer={
          <div className="flex flex-wrap justify-end gap-2">
            <Button variant="secondary" onClick={() => setKutuma(null)}>
              {t("common.close")}
            </Button>
            <Button
              onClick={() => void openUrl(KUTUMA_URL).catch(console.error)}
            >
              {t("meetings.kutuma.get")}
            </Button>
          </div>
        }
      >
        <p className="m-0 text-sm">{t("meetings.kutuma.missing")}</p>
      </Dialog>
      <Dialog
        open={email != null}
        onOpenChange={(open) => !open && setEmail(null)}
        title={t("meetings.email.title")}
        closeLabel={t("meetings.email.close")}
        footer={
          <div className="flex flex-wrap justify-end gap-2">
            <Button variant="secondary" onClick={() => setEmail(null)}>
              {t("meetings.email.close")}
            </Button>
            <Button variant="secondary" onClick={() => void copyEmail()}>
              {t("meetings.share.copy")}
            </Button>
            <Button onClick={() => void openEmail()}>
              {t("meetings.email.open")}
            </Button>
          </div>
        }
      >
        {email && (
          <div className="space-y-3">
            <label className="block space-y-1 text-sm">
              <span className="text-ink-3">{t("meetings.email.subject")}</span>
              <Input
                className="w-full"
                value={email.subject}
                onChange={(e) =>
                  setEmail({ ...email, subject: e.target.value })
                }
              />
            </label>
            <label className="block space-y-1 text-sm">
              <span className="text-ink-3">{t("meetings.email.body")}</span>
              <Textarea
                className="w-full min-h-56 select-text"
                value={email.body}
                onChange={(e) => setEmail({ ...email, body: e.target.value })}
              />
            </label>
            <p className="text-xs text-ink-3">
              {t("meetings.email.neverSent")}
            </p>
          </div>
        )}
      </Dialog>
    </SettingsGroup>
  );
};

/** Tags on a meeting, typed and removed. */
export const TagsEditor: React.FC<{
  meeting: Meeting;
  onChanged: () => void;
}> = ({ meeting, onChanged }) => {
  const { t } = useTranslation();
  const [value, setValue] = useState("");

  const setTags = async (tags: string[]) => {
    const r = await commands.setMeetingTags(meeting.id, tags);
    if (r.status === "error") toast.error(r.error);
    onChanged();
  };

  const add = () => {
    const tag = value.trim();
    if (!tag) return;
    setValue("");
    void setTags([...meeting.tags, tag]);
  };

  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {meeting.tags.map((tag) => (
        <span
          key={tag}
          className="inline-flex items-center gap-1 rounded-full border border-line px-2 py-0.5 text-xs text-ink-2"
        >
          {tag}
          <button
            type="button"
            className="cursor-pointer text-ink-3 hover:text-text"
            aria-label={t("meetings.tags.remove", { tag })}
            title={t("meetings.tags.remove", { tag })}
            onClick={() => void setTags(meeting.tags.filter((x) => x !== tag))}
          >
            <Xmark width={12} height={12} />
          </button>
        </span>
      ))}
      <input
        aria-label={t("meetings.tags.add")}
        placeholder={t("meetings.tags.add")}
        className="w-32 bg-transparent px-1 py-0.5 text-xs placeholder:text-ink-3 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent rounded"
        value={value}
        maxLength={40}
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === ",") {
            e.preventDefault();
            add();
          }
        }}
        onBlur={add}
      />
    </div>
  );
};

/** Names for You and Others, used in the transcript, notes and exports. */
export const SpeakerNames: React.FC<{
  meetingId: number;
  onChanged: () => void;
}> = ({ meetingId, onChanged }) => {
  const { t } = useTranslation();
  const [speakers, setSpeakers] = useState<MeetingSpeaker[]>([]);
  const [names, setNames] = useState<Record<string, string>>({});

  useEffect(() => {
    void commands.getMeetingSpeakers(meetingId).then((r) => {
      if (r.status === "ok") {
        setSpeakers(r.data);
        setNames(
          Object.fromEntries(
            r.data.map((s) => [s.speaker_key, s.display_name]),
          ),
        );
      }
    });
  }, [meetingId]);

  if (speakers.length === 0) return null;

  const saveName = async (s: MeetingSpeaker) => {
    const name = (names[s.speaker_key] ?? "").trim();
    if (name === s.display_name) return;
    const r = await commands.renameMeetingSpeaker(
      meetingId,
      s.speaker_key,
      name,
    );
    if (r.status === "error") toast.error(r.error);
    setSpeakers((list) =>
      list.map((x) =>
        x.speaker_key === s.speaker_key ? { ...x, display_name: name } : x,
      ),
    );
    onChanged();
  };

  return (
    <div className="flex flex-wrap gap-3 text-sm">
      {speakers.map((s) => (
        <label key={s.speaker_key} className="flex items-center gap-2">
          <span className="text-ink-3">
            {s.source === "mic" ? t("meetings.you") : t("meetings.others")}
          </span>
          <Input
            variant="compact"
            className="w-40"
            placeholder={t("meetings.speakers.placeholder")}
            value={names[s.speaker_key] ?? ""}
            onChange={(e) =>
              setNames({ ...names, [s.speaker_key]: e.target.value })
            }
            onBlur={() => void saveName(s)}
          />
        </label>
      ))}
    </div>
  );
};

/** The accuracy pass: waiting, downloading, transcribing, failed. */
export const AccuracyStatusLine: React.FC<{
  meeting: Meeting;
  modelId: string;
  /** The accuracy model's download size, for the question before it. */
  sizeMb: number;
  onChanged: () => void;
}> = ({ meeting, modelId, sizeMb, onChanged }) => {
  const { t, i18n } = useTranslation();
  const [text, setText] = useState<string | null>(null);
  const [answering, setAnswering] = useState(false);

  const answer = async (download: boolean) => {
    setAnswering(true);
    const r = await commands.answerMeetingAccuracyDownload(
      meeting.id,
      download,
    );
    setAnswering(false);
    if (r.status === "error") toast.error(r.error);
    onChanged();
  };

  useEffect(() => {
    const offPass = listen<AccuracyEvent>("meeting-accuracy", (e) => {
      if (e.payload.meeting_id !== meeting.id) return;
      const p = e.payload.progress;
      switch (p.stage) {
        case "downloading":
          setText(
            t("meetings.accuracy.downloading", {
              percent: Math.round(p.percent),
            }),
          );
          break;
        case "transcribing":
          setText(
            t("meetings.accuracy.transcribing", {
              done: p.done,
              total: p.total,
            }),
          );
          break;
        default:
          setText(null);
          onChanged();
      }
    });
    const offDownload = listen<{ model_id: string; percentage: number }>(
      "model-download-progress",
      (e) => {
        if (e.payload.model_id !== modelId) return;
        setText(
          t("meetings.accuracy.downloading", {
            percent: Math.round(e.payload.percentage),
          }),
        );
      },
    );
    return () => {
      void offPass.then((fn) => fn());
      void offDownload.then((fn) => fn());
    };
  }, [meeting.id, modelId, onChanged, t]);

  if (meeting.accuracy === "needs_download") {
    // Never downloaded without asking.
    const size = new Intl.NumberFormat(i18n.language, {
      maximumFractionDigits: 1,
    }).format(sizeMb / 1024);
    return (
      <div
        className="space-y-2 rounded-lg border border-line px-3 py-2"
        role="group"
        aria-label={t("meetings.accuracy.ask.title", { size })}
      >
        <p className="text-sm font-medium">
          {t("meetings.accuracy.ask.title", { size })}
        </p>
        <p className="text-xs text-ink-3">{t("meetings.accuracy.ask.body")}</p>
        <div className="flex gap-2">
          <Button
            variant="secondary"
            size="sm"
            disabled={answering}
            onClick={() => void answer(false)}
          >
            {t("meetings.accuracy.ask.notNow")}
          </Button>
          <Button
            variant="primary"
            size="sm"
            disabled={answering}
            onClick={() => void answer(true)}
          >
            {t("meetings.accuracy.ask.download")}
          </Button>
        </div>
      </div>
    );
  }
  if (meeting.accuracy === "pending") {
    return (
      <p className="flex items-center gap-2 text-xs text-ink-2" role="status">
        <Spinner className="h-3 w-3" />
        {text ?? t("meetings.accuracy.pending")}
      </p>
    );
  }
  if (meeting.accuracy === "done") {
    return <p className="text-xs text-ink-3">{t("meetings.accuracy.done")}</p>;
  }
  if (meeting.accuracy === "failed") {
    return (
      <div className="flex items-center gap-2 text-xs text-ink-2">
        <span>{t("meetings.accuracy.failed")}</span>
        <button
          type="button"
          className="underline cursor-pointer"
          onClick={() =>
            void commands.retryMeetingAccuracyPass(meeting.id).then((r) => {
              if (r.status === "error") toast.error(r.error);
              onChanged();
            })
          }
        >
          {t("meetings.accuracy.retry")}
        </button>
      </div>
    );
  }
  return null;
};

/** "Local AI only" for one meeting; the administrator may force it. */
export const LocalOnlySwitch: React.FC<{
  meeting: Meeting;
  forced: boolean;
  onChanged: () => void;
}> = ({ meeting, forced, onChanged }) => {
  const { t } = useTranslation();
  return (
    <div className="flex items-start gap-3">
      <Switch
        checked={forced || meeting.local_ai_only}
        disabled={forced}
        ariaLabel={t("meetings.ai.localOnly.label")}
        onChange={(on) =>
          void commands.setMeetingLocalAiOnly(meeting.id, on).then((r) => {
            if (r.status === "error") toast.error(r.error);
            onChanged();
          })
        }
      />
      <div className="text-sm">
        <p>{t("meetings.ai.localOnly.label")}</p>
        <p className="text-xs text-ink-3">
          {forced
            ? t("meetings.ai.localOnly.forced")
            : t("meetings.ai.localOnly.description")}
        </p>
      </div>
    </div>
  );
};
