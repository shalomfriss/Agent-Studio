// Drives a single run view: loads the run + its persisted trace, then subscribes
// to live `run-event`s until a terminal status. Dedupes by sequence and
// rehydrates from the store (a closed stream is not proof of completion).

import { useCallback, useEffect, useRef, useState } from "react";
import { api, onRunEvent, toAppError } from "./api";
import type { RunDetail, RunEventDto } from "./types";
import { TERMINAL_STATUSES } from "./types";

export interface RunController {
  detail: RunDetail | null;
  events: RunEventDto[];
  loading: boolean;
  error: string | null;
  isTerminal: boolean;
  cancel: () => Promise<void>;
}

export function useRun(runId: string | null): RunController {
  const [detail, setDetail] = useState<RunDetail | null>(null);
  const [events, setEvents] = useState<RunEventDto[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const seqSeen = useRef<Set<number>>(new Set());

  const refreshDetail = useCallback(async (id: string) => {
    try {
      setDetail(await api.getRun(id));
    } catch (e) {
      setError(toAppError(e).message);
    }
  }, []);

  const addEvents = useCallback((incoming: RunEventDto[]) => {
    setEvents((prev) => {
      const next = [...prev];
      for (const ev of incoming) {
        if (!seqSeen.current.has(ev.seq)) {
          seqSeen.current.add(ev.seq);
          next.push(ev);
        }
      }
      next.sort((a, b) => a.seq - b.seq);
      return next;
    });
  }, []);

  useEffect(() => {
    if (!runId) return;
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    seqSeen.current = new Set();
    setEvents([]);
    setDetail(null);
    setError(null);
    setLoading(true);

    (async () => {
      try {
        const [d, evs] = await Promise.all([api.getRun(runId), api.listRunEvents(runId)]);
        if (cancelled) return;
        setDetail(d);
        addEvents(evs);
        setLoading(false);

        if (!TERMINAL_STATUSES.includes(d.status)) {
          unlisten = await onRunEvent(runId, (ev) => {
            addEvents([ev]);
            // A status event means the run settled; pull the final record.
            if (ev.kind === "run.status") void refreshDetail(runId);
            else void refreshDetail(runId);
          });
        }
      } catch (e) {
        if (!cancelled) {
          setError(toAppError(e).message);
          setLoading(false);
        }
      }
    })();

    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, [runId, addEvents, refreshDetail]);

  const cancel = useCallback(async () => {
    if (!runId) return;
    try {
      await api.cancelRun(runId);
    } catch (e) {
      setError(toAppError(e).message);
    }
  }, [runId]);

  const isTerminal = detail ? TERMINAL_STATUSES.includes(detail.status) : false;

  return { detail, events, loading, error, isTerminal, cancel };
}
