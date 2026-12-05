import React from "react";
import { useTranslation } from "react-i18next";
import { useUpdateChannel } from "@/hooks/useUpdateChannel";

/** "v0.6.0-beta.1 Beta": the version, with a Beta tag on beta builds. */
export const VersionLabel: React.FC<{ className?: string }> = ({
  className = "",
}) => {
  const { t } = useTranslation();
  const { info } = useUpdateChannel();
  if (!info) return null;
  return (
    <span className={`inline-flex items-center gap-1.5 ${className}`}>
      {/* eslint-disable-next-line i18next/no-literal-string */}
      <span>v{info.version}</span>
      {info.running_beta && (
        <span className="rounded px-1.5 py-px text-[10px] font-semibold uppercase tracking-wide bg-accent/15 text-accent-text">
          {t("settings.about.version.beta")}
        </span>
      )}
    </span>
  );
};
