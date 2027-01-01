import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { commands, type ExportEntry } from "@/bindings";
import { SettingsGroup } from "../../ui/SettingsGroup";

/** Kusema Meetings: copies of notes made for another app (Kutuma): which
 * meeting, the format and when. Never a title or content. */
export const ExportLedger: React.FC = () => {
  const { t, i18n } = useTranslation();
  const [entries, setEntries] = useState<ExportEntry[]>([]);
  const timeFormat = new Intl.DateTimeFormat(i18n.language, {
    dateStyle: "short",
    timeStyle: "short",
  });

  const refresh = useCallback(async () => {
    const result = await commands.getExportLedger(null);
    if (result.status === "ok") setEntries(result.data);
  }, []);

  useEffect(() => {
    void refresh();
    const unlisten = listen("privacy-ledger-changed", () => void refresh());
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [refresh]);

  return (
    <SettingsGroup
      title={t("settings.privacy.exports.title")}
      description={t("settings.privacy.exports.description")}
    >
      <div className="px-4 py-3">
        {entries.length === 0 ? (
          <p className="m-0 text-sm text-ink-3">
            {t("settings.privacy.exports.empty")}
          </p>
        ) : (
          <table className="w-full text-sm">
            <thead className="text-ink-3 text-left">
              <tr>
                <th className="font-normal pb-1">
                  {t("settings.privacy.columns.time")}
                </th>
                <th className="font-normal pb-1">
                  {t("settings.privacy.exports.columns.what")}
                </th>
                <th className="font-normal pb-1">
                  {t("settings.privacy.exports.columns.meeting")}
                </th>
                <th className="font-normal pb-1 text-right">
                  {t("settings.privacy.exports.columns.format")}
                </th>
              </tr>
            </thead>
            <tbody>
              {entries.map((entry) => (
                <tr key={entry.id} className="align-top">
                  <td className="py-1 pr-2 whitespace-nowrap">
                    {timeFormat.format(entry.timestamp * 1000)}
                  </td>
                  <td className="py-1 pr-2">
                    {t(`settings.privacy.exports.kinds.${entry.kind}`)}
                  </td>
                  <td className="py-1 pr-2 whitespace-nowrap">
                    {t("settings.privacy.exports.meeting", {
                      id: entry.meeting_id,
                    })}
                  </td>
                  <td className="py-1 text-right whitespace-nowrap">
                    {entry.format === "docx"
                      ? t("settings.privacy.exports.formats.docx")
                      : t("settings.privacy.exports.formats.markdown")}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </SettingsGroup>
  );
};
