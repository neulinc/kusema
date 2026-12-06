import React from "react";
import { useTranslation } from "react-i18next";
import type { MeetingLevels } from "@/bindings";

const BARS = 24;

/** One row: bars lit from the start up to the level. */
const Row: React.FC<{ label: string; detail: string; level: number }> = ({
  label,
  detail,
  level,
}) => {
  const lit = Math.round(Math.min(1, Math.max(0, level)) * BARS);
  return (
    <div className="flex items-center gap-3">
      <div className="w-16 shrink-0" title={detail}>
        <span className="text-xs font-medium text-ink-2">{label}</span>
      </div>
      <div
        className="flex flex-1 items-end gap-[3px] h-4"
        role="meter"
        aria-label={detail}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(level * 100)}
      >
        {Array.from({ length: BARS }, (_, i) => (
          <span
            key={i}
            className={`flex-1 rounded-sm transition-[height,background-color] duration-75 motion-reduce:transition-none ${
              i < lit ? "bg-text" : "bg-line"
            }`}
            style={{ height: i < lit ? "100%" : "30%" }}
          />
        ))}
      </div>
    </div>
  );
};

/** Kusema Meetings: "You" and "Others" side by side, so a silent row shows
 * at a glance that one side isn't being heard. */
export const DualMeter: React.FC<{ levels: MeetingLevels }> = ({ levels }) => {
  const { t } = useTranslation();
  return (
    <div className="space-y-2" aria-label={t("meetings.meter.label")}>
      <Row
        label={t("meetings.you")}
        detail={t("meetings.meter.you")}
        level={levels.mic}
      />
      <Row
        label={t("meetings.others")}
        detail={t("meetings.meter.others")}
        level={levels.system}
      />
    </div>
  );
};
