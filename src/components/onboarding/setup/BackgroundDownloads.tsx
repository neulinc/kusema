import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { commands, type BuiltInAiStatus } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { BUILT_IN_ID } from "@/lib/localProviders";
import { useModelStore } from "@/stores/modelStore";

interface LocalAiProgress {
  model: string;
  downloaded: number;
  total: number;
}

const GB = 1024 * 1024 * 1024;

interface Row {
  key: string;
  label: string;
  /** Bytes done and in all, or null while it waits its turn. */
  progress: { downloaded: number; total: number } | null;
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
    });
  }

  if (rows.length === 0) return null;

  const gb = (bytes: number) =>
    (bytes / GB).toLocaleString(i18n.language, {
      minimumFractionDigits: 1,
      maximumFractionDigits: 1,
    });

  return (
    <div className="flex flex-col gap-[6px] text-small" role="status">
      <p className="m-0 font-medium">
        {t("onboarding.setup.done.background.title")}
      </p>
      {rows.map((row) => (
        <div
          key={row.key}
          className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-[12px] ps-[12px]"
        >
          <span className="min-w-0 truncate">{row.label}</span>
          {row.progress ? (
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
        {rows.some((r) => r.key === "ai")
          ? t("onboarding.setup.done.background.noteAi")
          : t("onboarding.setup.done.background.noteAccuracy")}
      </p>
    </div>
  );
};
