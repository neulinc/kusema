import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import {
  commands,
  type CorrectionModel,
  type BuiltInAiStatus,
  type BuiltInModelStatus,
} from "@/bindings";
import { BUILT_IN_ID } from "@/lib/localProviders";
import { useSettings } from "@/hooks/useSettings";
import { Button } from "../ui/Button";
import { Radio } from "../ui/Radio";

interface Progress {
  model: string;
  downloaded: number;
  total: number;
}

const gb = (mb: number) => Math.max(1, Math.round(mb / 1024));
const sizeLabel = (mb: number) =>
  mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb} MB`;

/**
 * Kusema's built-in local AI (Settings → AI, provider "Built-in"): pick a
 * model, download or delete it, and see whether it fits in memory now.
 */
export const BuiltInLocalAi: React.FC = () => {
  const { t } = useTranslation();
  const { settings } = useSettings();
  const [status, setStatus] = useState<BuiltInAiStatus | null>(null);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [correction, setCorrection] = useState<CorrectionModel | null>(null);
  const [error, setError] = useState<string | null>(null);
  const selected = settings?.post_process_models?.[BUILT_IN_ID] ?? "";

  const refresh = useCallback(() => {
    commands.getLocalAiStatus().then(setStatus).catch(console.error);
    commands.getCorrectionModel().then(setCorrection).catch(console.error);
  }, []);

  useEffect(() => {
    refresh();
    const unlisten = [
      listen<BuiltInAiStatus>("local-ai-status-changed", (e) => {
        setStatus(e.payload);
        commands.getCorrectionModel().then(setCorrection).catch(console.error);
      }),
      listen<Progress>("local-ai-download-progress", (e) =>
        setProgress(e.payload),
      ),
    ];
    return () => {
      unlisten.forEach((u) => u.then((f) => f()));
    };
  }, [refresh]);

  useEffect(() => {
    commands.getCorrectionModel().then(setCorrection).catch(console.error);
  }, [selected]);

  if (!status) return null;
  if (!status.supported)
    return (
      <p className="m-0 px-4 pb-3 text-sm text-ink-2" role="status">
        {t("settings.postProcessing.api.builtIn.unsupported")}
      </p>
    );

  const run = (p: Promise<{ status: string; error?: string }>) => {
    setError(null);
    p.then((r) => {
      if (r.status === "error") setError(r.error ?? null);
      refresh();
    }).catch((e) => setError(String(e)));
  };

  const row = (m: BuiltInModelStatus) => {
    const chosen = m.id === selected;
    const downloading = m.downloading && progress?.model === m.id;
    const percent =
      downloading && progress && progress.total > 0
        ? Math.floor((progress.downloaded / progress.total) * 100)
        : null;
    const notes: string[] = [
      t(
        m.notes === "full"
          ? "settings.postProcessing.api.builtIn.fullNotes"
          : "settings.postProcessing.api.builtIn.extractNotes",
      ),
    ];
    if (m.origin === "us_eu")
      notes.push(t("settings.postProcessing.api.builtIn.usEu"));
    if (!m.correction_ok)
      notes.push(t("settings.postProcessing.api.builtIn.noCorrection"));
    if (m.fits_now.kind === "too_big")
      notes.push(
        t("settings.postProcessing.api.builtIn.tooBig", {
          need: gb(m.fits_now.need_mb),
          free: gb(m.fits_now.free_mb),
        }),
      );
    if (!m.allowed)
      notes.push(t("settings.postProcessing.api.builtIn.notAllowed"));
    return (
      <li
        key={m.id}
        className="flex items-start gap-3 rounded-lg border border-line px-3 py-2"
      >
        <button
          type="button"
          role="radio"
          aria-checked={chosen}
          disabled={!m.allowed}
          onClick={() => run(commands.selectLocalAiModel(m.id, true))}
          className="mt-[2px] cursor-pointer disabled:cursor-not-allowed"
          aria-label={m.label}
        >
          <Radio checked={chosen} />
        </button>
        <div className="flex-1 text-sm">
          <div className="font-medium text-text">
            {m.label}{" "}
            <span className="font-normal text-ink-2">
              · {m.developer} · {m.license} · {sizeLabel(m.size_mb)}
            </span>
          </div>
          {notes.map((n) => (
            <p key={n} className="m-0 text-ink-2">
              {n}
            </p>
          ))}
          {m.download_error && !m.downloading && (
            <p className="m-0 text-error" role="alert">
              {t("settings.postProcessing.api.builtIn.downloadFailed", {
                error: m.download_error,
              })}
            </p>
          )}
          {status.running?.model === m.id && (
            <p className="m-0 text-ink-2">
              {t("settings.postProcessing.api.builtIn.running", {
                context: Math.round(status.running.context / 1024),
              })}
            </p>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {m.downloaded ? (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => run(commands.deleteLocalAiModel(m.id))}
            >
              {t("settings.postProcessing.api.builtIn.delete")}
            </Button>
          ) : m.downloading ? (
            <>
              <span className="text-sm text-ink-2" role="status">
                {percent === null
                  ? t("settings.postProcessing.api.builtIn.downloading")
                  : t(
                      "settings.postProcessing.api.builtIn.downloadingPercent",
                      {
                        percent,
                      },
                    )}
              </span>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => commands.cancelLocalAiDownload().then(refresh)}
              >
                {t("settings.postProcessing.api.builtIn.cancel")}
              </Button>
            </>
          ) : (
            <Button
              variant="secondary"
              size="sm"
              disabled={!m.allowed}
              onClick={() => run(commands.downloadLocalAiModel(m.id))}
            >
              {m.download_error
                ? t("settings.postProcessing.api.builtIn.retry")
                : t("settings.postProcessing.api.builtIn.download", {
                    size: sizeLabel(
                      m.size_mb +
                        (status.runtime_ready ? 0 : status.runtime_size_mb),
                    ),
                  })}
            </Button>
          )}
        </div>
      </li>
    );
  };

  const correctionLine = (() => {
    if (!correction || !selected) return null;
    if (correction.kind === "use")
      return correction.model === selected
        ? null
        : t("settings.postProcessing.api.builtIn.correctionUses", {
            model:
              status.models.find((m) => m.id === correction.model)?.label ??
              correction.model,
          });
    return correction.reason === "model_not_suitable"
      ? t("settings.postProcessing.api.builtIn.correctionUnavailable")
      : null;
  })();

  return (
    <div className="flex flex-col gap-2 px-4 pb-3">
      <p className="m-0 text-sm text-ink-2">
        {t("settings.postProcessing.api.builtIn.intro")}
      </p>
      <ul
        className="m-0 flex list-none flex-col gap-2 p-0"
        role="radiogroup"
        aria-label={t("settings.postProcessing.api.model.title")}
      >
        {status.models.map(row)}
      </ul>
      {!status.runtime_ready && (
        <p className="m-0 text-sm text-ink-2">
          {t("settings.postProcessing.api.builtIn.runtime", {
            size: sizeLabel(status.runtime_size_mb),
          })}
        </p>
      )}
      {correctionLine && (
        <p className="m-0 text-sm text-ink-2" role="status">
          {correctionLine}
        </p>
      )}
      {error && (
        <p className="m-0 text-sm text-danger" role="alert">
          {error}
        </p>
      )}
    </div>
  );
};
