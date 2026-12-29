import { useCallback } from "react";
import { commands } from "@/bindings";
import { useAdminPolicy } from "@/lib/cloudProviders";
import { useSettings } from "./useSettings";

/**
 * Simple or Advanced settings. New users start on Simple, everyone who
 * already used Kusema on Advanced (decided by the backend's migration);
 * the administrator's `SettingsMode` of `simple-locked` keeps Simple.
 */
export const useSettingsMode = () => {
  const { settings, refreshSettings } = useSettings();
  const policy = useAdminPolicy();
  const locked = policy.settings_mode === "simple-locked";
  const advanced = !locked && settings?.settings_mode === "advanced";
  const setAdvanced = useCallback(
    async (on: boolean) => {
      const result = await commands.setSettingsMode(on ? "advanced" : "simple");
      if (result.status === "ok") await refreshSettings();
    },
    [refreshSettings],
  );
  return { advanced, locked, setAdvanced };
};
