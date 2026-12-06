import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";

interface ConsentDialogProps {
  open: boolean;
  /** Offer "until Kusema restarts" (never when an administrator requires
   * the reminder, and never a permanent "don't show again"). */
  skippable: boolean;
  onConfirm: (skipUntilRestart: boolean) => void;
  onCancel: () => void;
}

/** Kusema Meetings: shown before every recording. Nothing records until
 * the user confirms. */
export const ConsentDialog: React.FC<ConsentDialogProps> = ({
  open,
  skippable,
  onConfirm,
  onCancel,
}) => {
  const { t } = useTranslation();
  const [skip, setSkip] = useState(false);
  const [showScript, setShowScript] = useState(false);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && onCancel()}
      title={t("meetings.consent.title")}
      closeLabel={t("meetings.consent.cancel")}
      footer={
        <div className="flex justify-end gap-2">
          <Button variant="secondary" onClick={onCancel}>
            {t("meetings.consent.cancel")}
          </Button>
          <Button
            variant="primary"
            onClick={() => onConfirm(skippable && skip)}
          >
            {t("meetings.consent.confirm")}
          </Button>
        </div>
      }
    >
      <div className="space-y-4">
        <p className="text-sm text-text">{t("meetings.consent.body")}</p>
        <div>
          <button
            type="button"
            className="text-sm text-ink-2 underline underline-offset-2 hover:text-text cursor-pointer"
            aria-expanded={showScript}
            onClick={() => setShowScript((v) => !v)}
          >
            {t("meetings.consent.scriptLabel")}
          </button>
          {showScript && (
            <blockquote className="mt-2 border-s-2 border-line-strong ps-3 text-sm italic text-ink-2 select-text">
              {t("meetings.consent.script")}
            </blockquote>
          )}
        </div>
        {skippable && (
          <label className="flex items-center gap-2 text-sm text-ink-2 cursor-pointer">
            <input
              type="checkbox"
              checked={skip}
              onChange={(e) => setSkip(e.target.checked)}
              className="accent-current"
            />
            {t("meetings.consent.skip")}
          </label>
        )}
      </div>
    </Dialog>
  );
};
