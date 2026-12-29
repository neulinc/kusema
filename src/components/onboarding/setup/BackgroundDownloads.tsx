import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { commands, type BuiltInAiStatus } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { BUILT_IN_ID } from "@/lib/localProviders";
import { useModelStore } from "@/stores/modelStore";
import { Button } from "../../ui/Button";

interface LocalAiProgress {
  model: string;
  downloaded: number;
  total: number;
}

const GB = 1024 * 1024 * 1024;
const STALLED_AFTER_MS = 5000;

interface Row {
  key: string;
  label: string;
  /** Bytes done and in all, or null while it waits its turn. */
  progress: { downloaded: number; total: number } | null;
  /** The download failed (with this error): Retry tries it again. */
  failed: string | null;
  retry: () => void;
}

/**
 * The Done screen's "still downloading in the background" list: the
 * built-in AI and the meetings accuracy model, while they download after
 * the speech model. Nothing when there's nothing left to download.
 */
export const BackgroundDownloads: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { getSetting } = useSettings();
  const [status, setStatus] = useState<BuiltInAiStatus | null>(null);
  const [aiProgress, setAiProgress] = useState<LocalAiProgress | null>(null);
  const models = useModelStore((s) => s.models);
  const modelProgress = useModelStore((s) => s.downloadProgress);
  const failedDownloads = useModelStore((s) => s.failedDownloads);
  const retryDownload = useModelStore((s) => s.retryDownload);

  useEffect(() => {
    commands.getLocalAiStatus().then(setStatus).catch(console.error);
    const unlisten = [
      listen<BuiltInAiStatus>("local-ai-status-changed", (e) =>
        setStatus(e.payload),
      ),
      listen<LocalAiProgress>("local-ai-download-progress", (e) =>
        setAiProgress(e.payload),
      ),
    ];
    return () => {
      unlisten.forEach((u) => u.then((f) => f()));
    };
  }, []);

  // Nothing has downloaded for a while: a row still "waiting" isn't queued
  // behind anything (say Kusema quit mid-download), so it offers Try again.
  const running =
    models.some((m) => m.is_downloading) ||
    (status?.models.some((m) => m.downloading) ?? false);
  const [stalled, setStalled] = useState(false);
  useEffect(() => {
    if (running) {
      setStalled(false);
      return;
    }
    const timer = setTimeout(() => setStalled(true), STALLED_AFTER_MS);
    return () => clearTimeout(timer);
  }, [running]);

  const rows: Row[] = [];

  const aiId =
    getSetting("post_process_provider_id") === BUILT_IN_ID
      ? getSetting("post_process_models")?.[BUILT_IN_ID]
      : undefined;
  const ai = status?.models.find((m) => m.id === aiId);
  if (status && ai && !(ai.downloaded && status.runtime_ready)) {
    rows.push({
      key: "ai",
      label: t("onboarding.setup.done.background.localAi"),
      progress:
        ai.downloading && aiProgress?.model === ai.id && aiProgress.total > 0
          ? aiProgress
          : null,
      failed: ai.downloading ? null : (ai.download_error ?? null),
      retry: () => {
        setAiProgress(null);
        commands.downloadLocalAiModel(ai.id).catch(console.error);
      },
    });
  }

  const meetings = getSetting("meetings");
  const accuracyId = meetings?.accuracy_model;
  const accuracy = models.find((m) => m.id === accuracyId);
  if (
    meetings?.accuracy_pass &&
    meetings.accuracy_download_approved &&
    accuracy &&
    !accuracy.is_downloaded
  ) {
    const p = modelProgress[accuracy.id];
    rows.push({
      key: "accuracy",
      label: t("onboarding.setup.done.background.accuracy"),
      progress: p && p.total > 0 ? p : null,
      failed: failedDownloads[accuracy.id] ?? null,
      retry: () => void retryDownload(accuracy.id),
    });
  }

  if (rows.length === 0) return null;
  // Not downloading and not failed: stopped, once nothing else is running.
  const stopped = (r: Row) => !r.failed && !r.progress && stalled;
  const needsRetry = (r: Row) => !!r.failed || stopped(r);

  const gb = (bytes: number) =>
    (bytes / GB).toLocaleString(i18n.language, {
      minimumFractionDigits: 1,
      maximumFractionDigits: 1,
    });

  return (
    <div className="flex flex-col gap-[6px] text-small" role="status">
      <p className="m-0 font-medium">
        {t(
          rows.every(needsRetry)
            ? "onboarding.setup.done.background.titleFailed"
            : "onboarding.setup.done.background.title",
        )}
      </p>
      {rows.map((row) => (
        <div
          key={row.key}
          className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-[12px] ps-[12px]"
        >
          <span className="min-w-0 truncate">{row.label}</span>
          {needsRetry(row) ? (
            <span className="flex items-center gap-[8px]">
              {row.failed ? (
                <span className="text-error" title={row.failed}>
                  {t("onboarding.setup.done.background.failed")}
                </span>
              ) : (
                <span className="text-ink-2">
                  {t("onboarding.setup.done.background.stopped")}
                </span>
              )}
              <Button variant="secondary" size="sm" onClick={row.retry}>
                {t("onboarding.setup.retryDownload")}
              </Button>
            </span>
          ) : row.progress ? (
            <span className="flex items-center gap-[8px] text-ink-2 tabular-nums">
              <span
                className="h-[6px] w-[96px] overflow-hidden rounded-full bg-line"
                aria-hidden="true"
              >
                <span
                  className="block h-full rounded-full bg-background-ui"
                  style={{
                    width: `${Math.min(100, (100 * row.progress.downloaded) / row.progress.total)}%`,
                  }}
                />
              </span>
              {t("onboarding.setup.done.background.size", {
                done: gb(row.progress.downloaded),
                total: gb(row.progress.total),
              })}
            </span>
          ) : (
            <span className="text-ink-2">
              {t("onboarding.setup.done.background.waiting")}
            </span>
          )}
        </div>
      ))}
      <p className="m-0 text-ink-2">
        {rows.some(needsRetry)
          ? t("onboarding.setup.done.background.noteFailed")
          : rows.some((r) => r.key === "ai")
            ? t("onboarding.setup.done.background.noteAi")
            : t("onboarding.setup.done.background.noteAccuracy")}
      </p>
    </div>
  );
};
