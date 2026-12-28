import React, { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  ArrowLeft,
  EditPencil as Pencil,
  Trash as Trash2,
} from "iconoir-react";
import {
  commands,
  type Meeting,
  type MeetingOptions,
  type MeetingSegment,
  type MeetingStorage,
} from "@/bindings";
import { useAdminPolicy } from "@/lib/cloudProviders";
import { useSettings } from "@/hooks/useSettings";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Dropdown } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";
import { SettingsGroup } from "../ui/SettingsGroup";
import { Textarea } from "../ui/Textarea";
import { ConsentDialog } from "./ConsentDialog";
import { DualMeter } from "./DualMeter";
import {
  AccuracyStatusLine,
  AiNotesPanel,
  LocalOnlySwitch,
  QuestionsPanel,
  SharePanel,
  SpeakerNames,
  TagsEditor,
} from "./MeetingAssist";
import { MeetingSettingsPanel } from "./MeetingSettingsPanel";
import {
  consumeStartRequest,
  formatBytes,
  formatClock,
  formatDuration,
  formatOffset,
  onMeetingStartRequest,
  useMeeting,
} from "./useMeeting";

const PAGE = 20;
const SEGMENT_PAGE = 200;
const RETENTION_CHOICES = [0, 1, 7, 30, 90];

type Translate = (key: string, options?: Record<string, unknown>) => string;

/** One line of transcript: who, when, what. */
const SegmentRow: React.FC<{
  segment: MeetingSegment;
  t: Translate;
  name?: string;
}> = ({ segment, t, name }) => {
  const mine = segment.source === "mic";
  return (
    <li className="flex gap-3 py-1.5">
      <div className="w-16 shrink-0 text-end">
        <div
          className={`text-xs font-semibold ${mine ? "text-text" : "text-ink-2"}`}
        >
          {name || (mine ? t("meetings.you") : t("meetings.others"))}
        </div>
        <div className="text-[11px] text-ink-3 tabular-nums">
          {formatOffset(segment.start_ms)}
        </div>
      </div>
      <p
        className={`text-sm leading-relaxed select-text ${
          mine ? "" : "border-s-2 border-line-strong ps-3"
        }`}
      >
        {segment.text}
      </p>
    </li>
  );
};

/** Notes saved as you type (after a pause). */
const NotesBox: React.FC<{ meetingId: number; initial: string }> = ({
  meetingId,
  initial,
}) => {
  const { t } = useTranslation();
  const [notes, setNotes] = useState(initial);
  const timer = useRef<number | null>(null);
  useEffect(() => setNotes(initial), [meetingId, initial]);
  const save = useCallback(
    (value: string) => {
      if (timer.current) window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => {
        void commands.setMeetingNotes(meetingId, value).then((r) => {
          if (r.status === "error") toast.error(r.error);
        });
      }, 600);
    },
    [meetingId],
  );
  return (
    <div className="space-y-1">
      <label
        className="text-xs font-medium uppercase tracking-wider text-ink-3"
        htmlFor={`meeting-notes-${meetingId}`}
      >
        {t("meetings.notes.label")}
      </label>
      <Textarea
        id={`meeting-notes-${meetingId}`}
        className="w-full select-text"
        value={notes}
        placeholder={t("meetings.notes.placeholder")}
        onChange={(e) => {
          setNotes(e.target.value);
          save(e.target.value);
        }}
      />
    </div>
  );
};

const ConfirmDialog: React.FC<{
  open: boolean;
  title: string;
  description: string;
  confirm: string;
  onConfirm: () => void;
  onCancel: () => void;
}> = ({ open, title, description, confirm, onConfirm, onCancel }) => {
  const { t } = useTranslation();
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && onCancel()}
      title={title}
      closeLabel={t("meetings.consent.cancel")}
      footer={
        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={onCancel}>
            {t("meetings.consent.cancel")}
          </Button>
          <Button variant="danger" onClick={onConfirm}>
            {confirm}
          </Button>
        </div>
      }
    >
      <p className="text-sm text-ink-2">{description}</p>
    </Dialog>
  );
};

/** An opened meeting: transcript, notes, rename, finish, delete. */
const MeetingDetail: React.FC<{
  meetingId: number;
  generation: number;
  finishing: boolean;
  onBack: () => void;
  onDelete: (meeting: Meeting) => void;
}> = ({ meetingId, generation, finishing, onBack, onDelete }) => {
  const { t, i18n } = useTranslation();
  const [meeting, setMeeting] = useState<Meeting | null>(null);
  const [segments, setSegments] = useState<MeetingSegment[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const [title, setTitle] = useState("");
  const [options, setOptions] = useState<MeetingOptions | null>(null);
  const [notesRunning, setNotesRunning] = useState(false);
  const [names, setNames] = useState<Record<string, string>>({});

  const load = useCallback(async () => {
    const m = await commands.getMeeting(meetingId);
    if (m.status === "ok") setMeeting(m.data);
    const page = await commands.getMeetingSegments(meetingId, SEGMENT_PAGE, 0);
    if (page.status === "ok") {
      setSegments(page.data.segments);
      setHasMore(page.data.has_more);
    }
    const speakers = await commands.getMeetingSpeakers(meetingId);
    if (speakers.status === "ok") {
      setNames(
        Object.fromEntries(
          speakers.data.map((s) => [s.speaker_key, s.display_name]),
        ),
      );
    }
  }, [meetingId]);

  useEffect(() => {
    void commands.getMeetingOptions().then((r) => {
      if (r.status === "ok") setOptions(r.data);
    });
    void commands.getMeetingJobs().then((r) => {
      if (r.status === "ok") setNotesRunning(r.data.notes.includes(meetingId));
    });
  }, [meetingId]);

  useEffect(() => {
    void load();
  }, [load, generation]);

  const loadMore = async () => {
    const page = await commands.getMeetingSegments(
      meetingId,
      SEGMENT_PAGE,
      segments.length,
    );
    if (page.status === "ok") {
      setSegments((s) => [...s, ...page.data.segments]);
      setHasMore(page.data.has_more);
    }
  };

  const saveTitle = async () => {
    const r = await commands.renameMeeting(meetingId, title);
    if (r.status === "error") toast.error(r.error);
    setRenaming(false);
    void load();
  };

  const finish = async () => {
    const r = await commands.finishMeetingTranscript(meetingId);
    if (r.status === "error") toast.error(r.error);
  };

  if (!meeting) return null;
  const date = new Intl.DateTimeFormat(i18n.language, {
    dateStyle: "full",
    timeStyle: "short",
  }).format(new Date(meeting.started_at));

  return (
    <div className="max-w-3xl w-full mx-auto space-y-5">
      <Button variant="ghost" size="sm" onClick={onBack}>
        <span className="inline-flex items-center gap-1.5">
          <ArrowLeft width={14} height={14} className="rtl:rotate-180" />
          {t("meetings.detail.back")}
        </span>
      </Button>

      <div className="space-y-1 px-1">
        {renaming ? (
          <div className="flex gap-2 items-center">
            <input
              aria-label={t("meetings.detail.titleLabel")}
              className="flex-1 px-2 py-1 text-lg bg-surface border border-line-strong rounded-lg focus:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              value={title}
              autoFocus
              onChange={(e) => setTitle(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void saveTitle();
                if (e.key === "Escape") setRenaming(false);
              }}
            />
            <Button size="sm" onClick={() => void saveTitle()}>
              {t("meetings.detail.save")}
            </Button>
          </div>
        ) : (
          <div className="flex items-center gap-2">
            <h1 className="text-lg font-semibold select-text">
              {meeting.title}
            </h1>
            <button
              type="button"
              className="p-1 rounded text-ink-3 hover:text-text cursor-pointer"
              title={t("meetings.detail.rename")}
              aria-label={t("meetings.detail.rename")}
              onClick={() => {
                setTitle(meeting.title);
                setRenaming(true);
              }}
            >
              <Pencil width={14} height={14} />
            </button>
          </div>
        )}
        <p className="text-sm text-ink-2">
          {date} · {formatDuration(meeting.duration_ms, t)}
        </p>
        {!meeting.system_audio && (
          <p className="text-xs text-ink-3">
            {t("meetings.detail.noSystemAudio")}
          </p>
        )}
        {meeting.audio_kept_until && (
          <p className="text-xs text-ink-3">
            {t("meetings.detail.audioKept", {
              date: new Intl.DateTimeFormat(i18n.language, {
                dateStyle: "medium",
              }).format(new Date(meeting.audio_kept_until)),
            })}
          </p>
        )}
        <AccuracyStatusLine
          meeting={meeting}
          modelId={options?.settings.accuracy_model ?? "turbo"}
          sizeMb={options?.accuracy_model?.size_mb ?? 1549}
          onChanged={() => void load()}
        />
        <div className="pt-1">
          <TagsEditor meeting={meeting} onChanged={() => void load()} />
        </div>
      </div>

      {(meeting.status === "interrupted" || finishing) && (
        <Alert variant="warning">
          <div className="space-y-2">
            <p className="font-medium">{t("meetings.interrupted.title")}</p>
            <p>{t("meetings.interrupted.description")}</p>
            <Button
              size="sm"
              variant="secondary"
              disabled={finishing}
              onClick={() => void finish()}
            >
              {finishing
                ? t("meetings.interrupted.finishing")
                : t("meetings.interrupted.finish")}
            </Button>
          </div>
        </Alert>
      )}

      <NotesBox meetingId={meeting.id} initial={meeting.notes} />

      {options && meeting.status === "complete" && (
        <>
          <div className="px-1">
            <LocalOnlySwitch
              meeting={meeting}
              forced={options.local_ai_only_policy}
              onChanged={() => void load()}
            />
          </div>
          <AiNotesPanel
            meeting={meeting}
            templates={options.templates}
            defaultTemplate={options.settings.default_template}
            running={notesRunning}
            onChanged={() => void load()}
          />
          <QuestionsPanel meeting={meeting} />
          <SharePanel meeting={meeting} />
        </>
      )}

      <SettingsGroup title={t("meetings.transcript.title")}>
        <div className="px-4 py-2">
          <SpeakerNames meetingId={meeting.id} onChanged={() => void load()} />
        </div>
        <div className="rounded-xl border border-line bg-surface px-4 py-3">
          {segments.length === 0 ? (
            <p className="text-sm text-ink-3">
              {t("meetings.transcript.emptyDone")}
            </p>
          ) : (
            <ul className="divide-y divide-line">
              {segments.map((s) => (
                <SegmentRow
                  key={s.id}
                  segment={s}
                  t={t}
                  name={names[s.speaker_key]}
                />
              ))}
            </ul>
          )}
          {hasMore && (
            <Button
              variant="ghost"
              size="sm"
              className="mt-2"
              onClick={() => void loadMore()}
            >
              {t("meetings.transcript.loadMore")}
            </Button>
          )}
        </div>
      </SettingsGroup>

      <div className="flex justify-end">
        <Button variant="danger" size="sm" onClick={() => onDelete(meeting)}>
          {t("meetings.list.delete")}
        </Button>
      </div>
    </div>
  );
};

export const MeetingsPage: React.FC = () => {
  const { t, i18n } = useTranslation();
  const policy = useAdminPolicy();
  const { getSetting, updateSetting } = useSettings();
  const { info, state, levels, liveSegments, recording, generation, refresh } =
    useMeeting();
  const [consentOpen, setConsentOpen] = useState(false);
  const [starting, setStarting] = useState(false);
  const [openId, setOpenId] = useState<number | null>(null);
  const [meetings, setMeetings] = useState<Meeting[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [storage, setStorage] = useState<MeetingStorage | null>(null);
  const [toDelete, setToDelete] = useState<Meeting | null>(null);
  const [deleteAllOpen, setDeleteAllOpen] = useState(false);
  const [tipDismissed, setTipDismissed] = useState(false);
  const [deviceNotice, setDeviceNotice] = useState(false);
  const [micFailed, setMicFailed] = useState(false);
  const [tag, setTag] = useState<string | null>(null);
  const [allTags, setAllTags] = useState<string[]>([]);
  const sawSystemAudio = useRef<number | null>(null);

  const loadList = useCallback(async () => {
    const page = await commands.listMeetings(PAGE, 0, tag);
    if (page.status === "ok") {
      setMeetings(page.data.meetings);
      setHasMore(page.data.has_more);
    }
    const s = await commands.getMeetingStorage();
    if (s.status === "ok") setStorage(s.data);
    const tags = await commands.listMeetingTags();
    if (tags.status === "ok") {
      setAllTags(tags.data);
      if (tag && !tags.data.includes(tag)) setTag(null);
    }
  }, [tag]);

  useEffect(() => {
    void loadList();
  }, [loadList, generation]);

  // Reload the list when a meeting starts, so it appears at once.
  useEffect(() => {
    if (recording) void loadList();
  }, [recording, state?.meeting_id, loadList]);

  useEffect(() => {
    if (state?.device_changed) {
      setDeviceNotice(true);
      const id = window.setTimeout(() => setDeviceNotice(false), 8000);
      return () => window.clearTimeout(id);
    }
  }, [state?.device_changed]);

  useEffect(() => {
    if (state?.system_audio && state.meeting_id != null) {
      sawSystemAudio.current = state.meeting_id;
    }
  }, [state?.system_audio, state?.meeting_id]);

  useEffect(() => {
    const off = listen<{ reason: string }>("meeting-ended", (e) => {
      setMicFailed(e.payload?.reason === "microphone_failed");
    });
    return () => {
      void off.then((fn) => fn());
    };
  }, []);

  const start = useCallback(
    async (confirmed: boolean, skipUntilRestart: boolean) => {
      setConsentOpen(false);
      setStarting(true);
      setMicFailed(false);
      setTipDismissed(false);
      const title = t("meetings.defaultTitle", {
        date: new Intl.DateTimeFormat(i18n.language, {
          dateStyle: "medium",
          timeStyle: "short",
        }).format(new Date()),
      });
      const result = await commands.startMeeting(
        title,
        confirmed,
        skipUntilRestart,
      );
      setStarting(false);
      if (result.status === "error") {
        toast.error(t("meetings.errors.start", { error: result.error }));
      } else {
        setOpenId(null);
      }
      void refresh();
    },
    [t, i18n.language, refresh],
  );

  // Every recording asks first, unless skipped until Kusema restarts.
  const requestStart = useCallback(async () => {
    const result = await commands.getMeetingsInfo();
    const needed = result.status !== "ok" || result.data.consent_needed;
    if (needed) {
      setConsentOpen(true);
    } else {
      void start(false, false);
    }
  }, [start]);

  // The tray's "Start Meeting…".
  useEffect(() => {
    if (consumeStartRequest()) void requestStart();
    return onMeetingStartRequest(() => void requestStart());
  }, [requestStart]);

  const stop = async () => {
    const r = await commands.stopMeeting();
    if (r.status === "error") toast.error(r.error);
  };

  const loadMore = async () => {
    const page = await commands.listMeetings(PAGE, meetings.length, tag);
    if (page.status === "ok") {
      setMeetings((m) => [...m, ...page.data.meetings]);
      setHasMore(page.data.has_more);
    }
  };

  const confirmDelete = async () => {
    if (!toDelete) return;
    const r = await commands.deleteMeeting(toDelete.id);
    if (r.status === "error") toast.error(r.error);
    if (openId === toDelete.id) setOpenId(null);
    setToDelete(null);
    void loadList();
  };

  const confirmDeleteAll = async () => {
    const r = await commands.deleteAllMeetings();
    if (r.status === "error") toast.error(r.error);
    setDeleteAllOpen(false);
    setOpenId(null);
    void loadList();
  };

  if (policy.disable_meetings || info?.available === false) {
    return null;
  }

  const finishing = info?.finishing ?? [];
  const deleteDialogs = (
    <>
      <ConfirmDialog
        open={toDelete != null}
        title={t("meetings.confirmDelete.title")}
        description={t("meetings.confirmDelete.description")}
        confirm={t("meetings.confirmDelete.confirm")}
        onConfirm={() => void confirmDelete()}
        onCancel={() => setToDelete(null)}
      />
      <ConfirmDialog
        open={deleteAllOpen}
        title={t("meetings.confirmDeleteAll.title")}
        description={t("meetings.confirmDeleteAll.description")}
        confirm={t("meetings.confirmDeleteAll.confirm")}
        onConfirm={() => void confirmDeleteAll()}
        onCancel={() => setDeleteAllOpen(false)}
      />
    </>
  );

  const consent = (
    <ConsentDialog
      open={consentOpen}
      skippable={info?.consent_skippable ?? false}
      onConfirm={(skip) => void start(true, skip)}
      onCancel={() => setConsentOpen(false)}
    />
  );

  if (openId != null && openId !== state?.meeting_id) {
    return (
      <>
        <MeetingDetail
          meetingId={openId}
          generation={generation}
          finishing={finishing.includes(openId)}
          onBack={() => setOpenId(null)}
          onDelete={setToDelete}
        />
        {deleteDialogs}
        {consent}
      </>
    );
  }

  const live = state?.meeting_id != null && state.status != null;
  const processing = state?.status === "processing";
  const retention = getSetting("meeting_audio_retention_days") ?? 0;
  const maxDays = info?.max_retention_days ?? null;
  const retentionOptions = RETENTION_CHOICES.filter(
    (d) => maxDays == null || d <= maxDays,
  ).map((d) => ({
    value: String(d),
    label:
      d === 0
        ? t("meetings.storage.retention.never")
        : t("meetings.storage.retention.days", { count: d }),
  }));
  const systemNotice =
    recording && !state?.system_audio
      ? sawSystemAudio.current === state?.meeting_id
        ? t("meetings.notices.systemAudioLost")
        : t("meetings.notices.systemAudioUnavailable")
      : null;

  return (
    <div className="max-w-3xl w-full mx-auto space-y-6">
      <div className="rounded-xl border border-line bg-surface px-4 py-4 space-y-3">
        <div className="flex items-center gap-2">
          <h1 className="text-lg font-semibold">{t("meetings.title")}</h1>
          <span className="rounded px-1.5 py-px text-[10px] font-semibold uppercase tracking-wide bg-accent/15 text-accent-text">
            {t("meetings.beta")}
          </span>
        </div>
        <p className="text-sm text-ink-2">{t("meetings.introAi")}</p>

        {live ? (
          <div className="space-y-4 pt-1">
            <div className="flex items-center gap-3">
              {recording ? (
                <span className="inline-flex items-center gap-2 text-sm font-medium">
                  <span
                    className="h-2.5 w-2.5 rounded-full bg-error animate-pulse motion-reduce:animate-none"
                    aria-hidden
                  />
                  {t("meetings.recording")}
                </span>
              ) : (
                <span className="text-sm font-medium text-ink-2">
                  {processing ? t("meetings.finishing") : null}
                </span>
              )}
              <span className="text-sm tabular-nums text-ink-2" role="timer">
                {formatClock(state?.elapsed_ms ?? 0)}
              </span>
              <div className="flex-1" />
              {recording && (
                <Button variant="primary" onClick={() => void stop()}>
                  {t("meetings.stop")}
                </Button>
              )}
            </div>
            {recording && <DualMeter levels={levels} />}
            {state?.catching_up && (
              <p className="text-xs text-ink-2" role="status">
                {t("meetings.catchingUp")}
              </p>
            )}
            {systemNotice && <Alert variant="warning">{systemNotice}</Alert>}
            {deviceNotice && (
              <Alert variant="info">
                {t("meetings.notices.deviceChanged")}
              </Alert>
            )}
            {state?.headphones_tip && !tipDismissed && (
              <Alert variant="info">
                <div className="flex items-start gap-3">
                  <span className="flex-1">
                    {t("meetings.notices.headphonesTip")}
                  </span>
                  <button
                    type="button"
                    className="text-xs underline cursor-pointer"
                    onClick={() => setTipDismissed(true)}
                  >
                    {t("meetings.notices.dismiss")}
                  </button>
                </div>
              </Alert>
            )}
            {state?.storage_error && (
              <Alert variant="error">
                {t("meetings.notices.storageError")}
              </Alert>
            )}
            {state?.meeting_id != null && (
              <NotesBox meetingId={state.meeting_id} initial="" />
            )}
            <div className="space-y-1">
              <p className="text-xs font-medium uppercase tracking-wider text-ink-3">
                {t("meetings.transcript.title")}
              </p>
              {liveSegments.length === 0 ? (
                <p className="text-sm text-ink-3">
                  {t("meetings.transcript.empty")}
                </p>
              ) : (
                <ul className="divide-y divide-line" aria-live="polite">
                  {liveSegments.map((s) => (
                    <SegmentRow key={s.id} segment={s} t={t} />
                  ))}
                </ul>
              )}
            </div>
          </div>
        ) : (
          <div className="space-y-3 pt-1">
            {micFailed && (
              <Alert variant="warning">{t("meetings.notices.micFailed")}</Alert>
            )}
            <Button
              variant="primary"
              disabled={starting}
              onClick={() => void requestStart()}
            >
              {t("meetings.start")}
            </Button>
          </div>
        )}
      </div>

      <SettingsGroup title={t("meetings.list.title")}>
        {allTags.length > 0 && (
          <div
            className="flex flex-wrap items-center gap-1.5 px-4 py-2"
            role="group"
            aria-label={t("meetings.tags.filter")}
          >
            <span className="text-xs text-ink-3">
              {t("meetings.tags.filter")}
            </span>
            {[null, ...allTags].map((x) => (
              <button
                key={x ?? ""}
                type="button"
                aria-pressed={tag === x}
                className={`rounded-full border px-2 py-0.5 text-xs cursor-pointer ${
                  tag === x
                    ? "border-text text-text"
                    : "border-line text-ink-2 hover:text-text"
                }`}
                onClick={() => setTag(x)}
              >
                {x ?? t("meetings.tags.all")}
              </button>
            ))}
          </div>
        )}
        <div className="rounded-xl border border-line bg-surface">
          {meetings.length === 0 ? (
            <p className="px-4 py-3 text-sm text-ink-3">
              {t("meetings.list.empty")}
            </p>
          ) : (
            <ul className="divide-y divide-line">
              {meetings.map((m) => {
                const isLive = m.id === state?.meeting_id && recording;
                const status =
                  m.status === "interrupted"
                    ? t("meetings.list.statusInterrupted")
                    : m.status === "processing" || finishing.includes(m.id)
                      ? t("meetings.list.statusProcessing")
                      : m.status === "recording"
                        ? t("meetings.recording")
                        : null;
                return (
                  <li
                    key={m.id}
                    className="flex items-center gap-3 px-4 py-2.5"
                  >
                    <button
                      type="button"
                      className="flex-1 min-w-0 text-start cursor-pointer disabled:cursor-default"
                      disabled={isLive}
                      onClick={() => setOpenId(m.id)}
                    >
                      <div className="text-sm font-medium truncate">
                        {m.title}
                      </div>
                      <div className="text-xs text-ink-3">
                        {new Intl.DateTimeFormat(i18n.language, {
                          dateStyle: "medium",
                          timeStyle: "short",
                        }).format(new Date(m.started_at))}
                        {" · "}
                        {formatDuration(m.duration_ms, t)}
                        {m.tags.length > 0 && ` · ${m.tags.join(", ")}`}
                      </div>
                    </button>
                    {status && (
                      <span className="text-xs text-ink-2 shrink-0">
                        {status}
                      </span>
                    )}
                    {!isLive && (
                      <>
                        <Button
                          variant="ghost"
                          size="sm"
                          onClick={() => setOpenId(m.id)}
                        >
                          {t("meetings.list.open")}
                        </Button>
                        <button
                          type="button"
                          className="p-1.5 rounded-md text-ink-3 hover:text-error cursor-pointer"
                          title={t("meetings.list.delete")}
                          aria-label={t("meetings.list.delete")}
                          onClick={() => setToDelete(m)}
                        >
                          <Trash2 width={16} height={16} />
                        </button>
                      </>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
          {hasMore && (
            <div className="px-4 py-2">
              <Button variant="ghost" size="sm" onClick={() => void loadMore()}>
                {t("meetings.list.loadMore")}
              </Button>
            </div>
          )}
        </div>
      </SettingsGroup>

      <SettingsGroup title={t("meetings.storage.title")}>
        <SettingContainer
          title={t("meetings.storage.retention.label")}
          description={t("meetings.storage.retention.description")}
          descriptionMode="inline"
          layout="stacked"
          grouped
        >
          <Dropdown
            options={retentionOptions}
            selectedValue={String(Math.min(retention, maxDays ?? retention))}
            onSelect={(v) =>
              void updateSetting("meeting_audio_retention_days", Number(v))
            }
          />
        </SettingContainer>
        {maxDays != null && (
          <p className="px-4 text-xs text-ink-3">
            {t("meetings.storage.retention.limited", { count: maxDays })}
          </p>
        )}
        <div className="px-4 space-y-2 text-sm text-ink-2">
          {storage && (
            <p>
              {t("meetings.storage.used", {
                size: formatBytes(
                  storage.database_bytes + storage.audio_bytes,
                  i18n.language,
                ),
              })}
            </p>
          )}
          <p className="text-xs text-ink-3">{t("meetings.encryption")}</p>
        </div>
        {meetings.length > 0 && (
          <div className="px-4">
            <Button
              variant="danger"
              size="sm"
              onClick={() => setDeleteAllOpen(true)}
            >
              {t("meetings.list.deleteAll")}
            </Button>
          </div>
        )}
      </SettingsGroup>

      <MeetingSettingsPanel />

      {deleteDialogs}
      {consent}
    </div>
  );
};
