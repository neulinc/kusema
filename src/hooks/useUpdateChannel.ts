import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { commands, type UpdateChannelInfo } from "@/bindings";

/** Kusema: the update channel, the version, and whether this copy is a beta. */
export const useUpdateChannel = () => {
  const [info, setInfo] = useState<UpdateChannelInfo | null>(null);

  const refresh = useCallback(async () => {
    try {
      setInfo(await commands.getUpdateChannelInfo());
    } catch (error) {
      console.error("Failed to read the update channel:", error);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const unlisten = listen<{ setting: string }>("settings-changed", (e) => {
      if (e.payload?.setting === "beta_updates") void refresh();
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [refresh]);

  return { info, refresh };
};
