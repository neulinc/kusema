import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  commands,
  type MeetingLevels,
  type MeetingSegment,
  type MeetingState,
  type MeetingsInfo,
} from "@/bindings";

const EMPTY_LEVELS: MeetingLevels = { mic: 0, system: 0 };
const PAGE = 500;

const bySpeechTime = (a: MeetingSegment, b: MeetingSegment) =>
  a.start_ms - b.start_ms || a.source.localeCompare(b.source);

/** Adds segments not already there (by id), in time order. */
const merged = (current: MeetingSegment[], more: MeetingSegment[]) => {
  const ids = new Set(current.map((s) => s.id));
  return [...current, ...more.filter((s) => !ids.has(s.id))].sort(bySpeechTime);
};

/** Kusema Meetings: the live meeting, as the backend reports it. */
export const useMeeting = () => {
  const [info, setInfo] = useState<MeetingsInfo | null>(null);
  const [state, setState] = useState<MeetingState | null>(null);
  const [levels, setLevels] = useState<MeetingLevels>(EMPTY_LEVELS);
  const [liveSegments, setLiveSegments] = useState<MeetingSegment[]>([]);
  // Bumped whenever a meeting ends or finishes, so lists reload.
  const [generation, setGeneration] = useState(0);

  const refresh = useCallback(async () => {
    const result = await commands.getMeetingsInfo();
    if (result.status === "ok") {
      setInfo(result.data);
      setState(result.data.state);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const offs = [
      listen<MeetingState>("meeting-state", (e) => {
        setState((previous) => {
          // A new meeting: start a fresh live transcript.
          if (e.payload.meeting_id !== previous?.meeting_id) {
            setLiveSegments([]);
          }
          return e.payload;
        });
      }),
      listen<MeetingLevels>("meeting-level", (e) => setLevels(e.payload)),
      listen<MeetingSegment>("meeting-segment", (e) =>
        setLiveSegments((segments) => merged(segments, [e.payload])),
      ),
      listen("meeting-ended", () => {
        setLevels(EMPTY_LEVELS);
        setGeneration((g) => g + 1);
        void refresh();
      }),
      listen("meeting-finished", () => {
        setGeneration((g) => g + 1);
        void refresh();
      }),
      listen<{ setting: string }>("settings-changed", (e) => {
        if (e.payload?.setting === "meeting_audio_retention_days") {
          void refresh();
        }
      }),
    ];
    return () => {
      for (const off of offs) void off.then((fn) => fn());
    };
  }, [refresh]);

  // Opening the page mid-meeting: what was transcribed before it opened.
  const liveId = state?.status === "recording" ? state.meeting_id : null;
  useEffect(() => {
    if (liveId == null) return;
    let cancelled = false;
    void (async () => {
      for (let offset = 0; !cancelled; offset += PAGE) {
        const result = await commands.getMeetingSegments(liveId, PAGE, offset);
        if (cancelled || result.status !== "ok") return;
        setLiveSegments((segments) =>
          merged(
            segments.filter((s) => s.meeting_id === liveId),
            result.data.segments,
          ),
        );
        if (!result.data.has_more) return;
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [liveId]);

  const recording = state?.status === "recording";
  return {
    info,
    state,
    levels,
    liveSegments,
    recording,
    generation,
    refresh,
  };
};

/** "1 h 05 min", "12 min", "40 s". */
export const formatDuration = (
  ms: number,
  t: (key: string, options?: Record<string, unknown>) => string,
): string => {
  const total = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  if (h > 0) return t("meetings.duration.hm", { h, m });
  if (m > 0) return t("meetings.duration.m", { m });
  return t("meetings.duration.s", { s: total });
};

/** The running timer: 0:42, 12:05, 1:02:09. */
export const formatClock = (ms: number): string => {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const two = (n: number) => n.toString().padStart(2, "0");
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
};

/** Where in the meeting a segment starts: 3:07. */
export const formatOffset = (ms: number): string => formatClock(ms);

/** Bytes, readably, in the user's locale. */
export const formatBytes = (bytes: number, locale: string): string => {
  const units = ["byte", "kilobyte", "megabyte", "gigabyte"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return new Intl.NumberFormat(locale, {
    style: "unit",
    unit: units[unit],
    unitDisplay: "short",
    maximumFractionDigits: unit === 0 ? 0 : 1,
  }).format(value);
};

/* The tray's "Start Meeting…" arrives in App, which opens this page: the
 * request waits here until the page is there to show the consent reminder. */
let pendingStart = false;
const startListeners = new Set<() => void>();

export const requestMeetingStart = () => {
  if (startListeners.size > 0) {
    startListeners.forEach((listener) => listener());
  } else {
    pendingStart = true;
  }
};

export const consumeStartRequest = (): boolean => {
  const pending = pendingStart;
  pendingStart = false;
  return pending;
};

export const onMeetingStartRequest = (listener: () => void) => {
  startListeners.add(listener);
  return () => {
    startListeners.delete(listener);
  };
};
