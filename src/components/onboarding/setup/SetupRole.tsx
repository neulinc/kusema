import React from "react";
import { useTranslation } from "react-i18next";
import type { Role } from "@/bindings";
import { Button } from "../../ui/Button";
import { Radio } from "../../ui/Radio";
import { useOnboardingStore } from "../onboardingStore";
import { SetupScreen } from "./SetupScreen";

export const ROLES: Role[] = ["law", "healthcare", "student", "general"];

interface SetupRoleProps {
  progress: { index: number; count: number };
  download: React.ReactNode;
  onBack: () => void;
  onContinue: () => void;
}

/** Smart setup: one question, so the defaults fit. */
export const SetupRole: React.FC<SetupRoleProps> = ({
  progress,
  download,
  onBack,
  onContinue,
}) => {
  const { t } = useTranslation();
  const { role, set } = useOnboardingStore();

  return (
    <SetupScreen
      progress={progress}
      title={t("onboarding.setup.role.title")}
      sub={t("onboarding.setup.role.sub")}
      onBack={onBack}
      hint={download}
      primary={
        <Button
          variant="primary"
          size="lg"
          disabled={!role}
          onClick={onContinue}
        >
          {t("onboarding.shell.continue")}
        </Button>
      }
    >
      <div
        role="radiogroup"
        aria-label={t("onboarding.setup.role.title")}
        className="flex flex-col gap-[8px]"
      >
        {ROLES.map((r) => (
          <button
            key={r}
            type="button"
            role="radio"
            aria-checked={role === r}
            onClick={() => set({ role: r })}
            className={`flex cursor-pointer items-start gap-[12px] rounded-lg border px-[14px] py-[10px] text-start focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${
              role === r ? "border-background-ui" : "border-line-strong"
            }`}
          >
            <Radio checked={role === r} className="mt-[2px]" />
            <span className="flex flex-col">
              <span className="font-medium">
                {t(`onboarding.setup.role.${r}.name`)}
              </span>
              <span className="text-small text-ink-2">
                {t(`onboarding.setup.role.${r}.what`)}
              </span>
            </span>
          </button>
        ))}
      </div>
    </SetupScreen>
  );
};
