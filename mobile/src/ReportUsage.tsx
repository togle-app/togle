import React, { useEffect, useRef, useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import { REQUEST_TIME_ERROR, coalesceChatReads, requestTimeMessage } from '../../src/shared/reach-time';
import { sameHistory, shouldKeepCachedChatRows, type ChatFollowEvent } from '../../src/shared/phone-report';
import type { Device } from './device-client';
import type { PhoneQuery, PhoneReport, PhoneSessionReport, PhoneUsage } from './phone-report';
import { isAppVisible, refreshWhileVisible } from './refresh';
import { ReportReadCanceled } from './report-reads';
import { useTheme } from './ui';

export type LoadReport = {
  (device: string, query: PhoneQuery): Promise<PhoneReport>;
  cancelWaiting?(device: string, query: PhoneQuery): void;
  follow?(device: string, task: string, recent: PhoneSessionReport | undefined, update: (event: ChatFollowEvent) => void): (() => void) | undefined;
};

/**
 * Reports kept in memory so a place can open with what was read last. The workspace removes reports a computer stops sharing.
 */
type KeptReport = {
  report: PhoneReport;
  expanded?: PhoneSessionReport;
  lastRead?: { revision: string; at: number };
};
export type KeptReports = Map<string, KeptReport>;
const KEPT_MOST = 12;
const CHAT_REOPEN_FRESH_MS = 1_000;

export const reportKey = (device: string, session?: string) =>
  JSON.stringify([device, session ?? '']);

const visibleReport = (entry?: KeptReport) => entry?.expanded ?? entry?.report;

/** Keep rows that have moved off the recent page while the reader has older messages open. */
function rowsBefore(previous: PhoneSessionReport, recent: PhoneSessionReport) {
  if (!sameHistory(previous.history, recent.history)) return;
  const first = recent.activity[0];
  if (!first) return;
  const overlap = previous.activity.findIndex(entry => entry.kind === first.kind && entry.at === first.at &&
    (first.id === undefined ? entry.text === first.text : entry.id === first.id));
  if (overlap !== -1) return previous.activity.slice(0, overlap);
}

function keepEarlier(report: PhoneReport, previous?: PhoneSessionReport): PhoneSessionReport | undefined {
  if (!previous || report.kind !== 'session' || !report.history) return;
  const prefix = rowsBefore(previous, report);
  if (!prefix) return;
  return { ...report, activity: [...prefix, ...report.activity],
    history: { ...report.history, earlier: previous.history?.earlier } };
}

export function keepReport(
  kept: KeptReports,
  key: string,
  report: PhoneReport,
  revision?: string,
) {
  // The preview and the open conversation can both receive the same reply.
  const cached = kept.get(key);
  kept.delete(key);
  const entry = cached?.report === report ? cached : {
    report,
    expanded: keepEarlier(report, cached?.expanded),
    lastRead: revision === undefined ? undefined : { revision, at: Date.now() },
  };
  kept.set(key, entry);
  for (const oldest of kept.keys()) {
    if (kept.size <= KEPT_MOST) break;
    kept.delete(oldest);
  }
  return entry.expanded ?? entry.report;
}

/** Where the reading of a report stands: the computer shares none, it is on its way, it is here, or it could not be read. */
export type ReportStatus = 'off' | 'loading' | 'ready' | 'failed';

/**
 * A computer's report, read again while it is looked at. A computer that stops sharing has its report taken off the
 * screen at once. One that only goes offline keeps the last report on the screen: nothing newer can be read until it
 * is back, and what was read is not lost under the reader's eyes.
 */
export function usePhoneReportState(
  host: Device,
  active: boolean,
  load: LoadReport,
  session?: string,
  revision?: string,
  sharedReports?: KeptReports,
  immediateRevision?: string,
  confirmedReply?: string,
) {
  const keptKey = reportKey(host.device, session);
  const [localReports] = useState<KeptReports>(() => new Map());
  const kept = sharedReports ?? localReports;
  const [report, setReport] = useState(() => visibleReport(kept.get(keptKey)));
  const [failure, setFailure] = useState<'unavailable' | 'request-time'>();
  const [earlierState, setEarlierState] = useState<'loading' | 'unavailable' | 'request-time'>();
  const refreshRef = useRef<((coalesce?: boolean) => void) | undefined>(undefined);
  const earlierRef = useRef<(() => Promise<void>) | undefined>(undefined);
  const summary = { revision, immediateRevision, confirmedReply };
  const latest = useRef(summary);
  latest.current = summary;
  const previous = useRef(summary);
  const confirmed = host.online && !host.tasksPending;
  const revoked = confirmed && (host.phoneReports !== true ||
    (session === undefined && host.agentUsage === false) ||
    (session !== undefined && !host.tasks.some(task =>
      task.key === session && (task.mine || task.canRead === true))));
  const share = confirmed && !revoked;
  const live = host.chatFollow === true && session !== undefined;
  const device = host.device;
  useEffect(() => {
    if (!revoked) return;
    kept.delete(keptKey);
    setReport(undefined);
    setFailure(undefined);
  }, [revoked, kept, keptKey]);
  useEffect(() => {
    if (!share || !active) return;

    previous.current = latest.current;
    setEarlierState(undefined);
    const query: PhoneQuery = session
      ? { kind: 'session', task: session, view: 'chat' }
      : { kind: 'usage' };
    let viewing = true;
    let unwatch: (() => void) | undefined;
    let watching = 0;
    let liveFailed = false;
    let fallback: ReturnType<typeof refreshWhileVisible> | undefined;
    let pending = false;
    let earlierQuery: PhoneQuery | undefined;
    let reread: 'requested' | 'after-failure' | undefined;
    const refresh = (scheduled = false) => {
      if (!viewing || !isAppVisible() || unwatch) return;
      if (pending) {
        reread = scheduled ? reread ?? 'after-failure' : 'requested';
        return;
      }
      pending = true;
      reread = undefined;
      const requestedRevision = latest.current.revision;
      load(device, query)
        .then(value => {
          if (!viewing || unwatch) return;
          if (value.kind === 'session' && value.livePreview) reread = 'requested';
          else if (reread === 'after-failure') reread = undefined;
          fallback?.reset();
          setReport(keepReport(kept, keptKey, value, requestedRevision));
          setFailure(undefined);
        })
        .catch(error => {
          if (!viewing || unwatch || error instanceof ReportReadCanceled) return;
          setFailure(requestTimeMessage(error) ? 'request-time' : 'unavailable');
        })
        .finally(() => {
          pending = false;
          if (reread) refresh();
        });
    };
    earlierRef.current = async () => {
      if (!viewing || !session || earlierQuery || !isAppVisible()) return;
      const initial = visibleReport(kept.get(keptKey));
      if (initial?.kind !== 'session' || !initial.history?.earlier) return;
      const { session: conversation, recorded, earlier: before } = initial.history;
      const older = { session: conversation, recorded, before };
      earlierQuery = { kind: 'session', task: session, view: 'chat', older };
      setEarlierState('loading');
      try {
        const page = await load(device, earlierQuery);
        if (!viewing) return;
        setEarlierState(undefined);
        if (!isAppVisible()) return;
        const cached = kept.get(keptKey);
        const current = visibleReport(cached);
        if (!cached || current?.kind !== 'session' || !current.history || page.kind !== 'session' ||
          page.task !== session || !sameHistory(initial.history, page.history) || page.history?.before !== before ||
          page.history.earlier === before) throw new Error('Earlier messages are unavailable.');
        const prefix = rowsBefore(initial, current);
        if (!prefix) throw new Error('The conversation changed while reading earlier messages.');
        const expanded = { ...current, activity: [...page.activity, ...prefix, ...current.activity],
          history: { ...current.history, earlier: page.history.earlier } };
        // The recent page and its cursor remain the base for compact live replies.
        kept.set(keptKey, { ...cached, expanded });
        setReport(expanded);
      } catch (error) {
        if (viewing) setEarlierState(error instanceof ReportReadCanceled ? undefined :
          requestTimeMessage(error) ? 'request-time' : 'unavailable');
      } finally {
        earlierQuery = undefined;
      }
    };
    const reads = coalesceChatReads(refresh);
    refreshRef.current = coalesce => { if (!unwatch) reads.request(coalesce); };
    function stopFollowing() {
      watching++;
      unwatch?.();
      unwatch = undefined;
    }
    function startFollowing(): boolean {
      if (!live || !session || !load.follow || liveFailed) return false;
      if (unwatch) return true;
      const attempt = ++watching;
      const recent = kept.get(keptKey)?.report;
      const stop = load.follow(device, session, recent?.kind === 'session' ? recent : undefined, event => {
        if (!viewing || !isAppVisible() || watching !== attempt) return;
        if (!('report' in event)) {
          liveFailed = true;
          stopFollowing();
          reads.request();
          return;
        }
        const cached = kept.get(keptKey)?.report;
        const value = cached?.kind === 'session' && shouldKeepCachedChatRows(event.report, cached)
          ? { ...event.report, activity: cached.activity, history: cached.history } : event.report;
        fallback?.reset();
        setReport(keepReport(kept, keptKey, value, latest.current.revision));
        setFailure(undefined);
      });
      if (watching !== attempt) { stop?.(); return false; }
      unwatch = stop;
      return !!stop;
    }
    const cached = kept.get(keptKey);
    const lastRead = cached?.lastRead;
    const age = lastRead ? Date.now() - lastRead.at : Infinity;
    const reuse = query.kind === 'session' && !previous.current.confirmedReply && sharedReports && cached &&
      lastRead?.revision === previous.current.revision && age >= 0 && age < CHAT_REOPEN_FRESH_MS;
    if (reuse) {
      setReport(keepReport(kept, keptKey, cached.report));
      setFailure(undefined);
    }
    // Reconcile a quiet conversation after a minute, or account limits after three.
    fallback = refreshWhileVisible(scheduled => {
      if (scheduled) refresh(true);
      else if (!startFollowing()) reads.request();
    }, session ? 60_000 : 180_000, live || !reuse || (cached.report.kind === 'session' && cached.report.livePreview === true), stopFollowing);
    return () => {
      viewing = false;
      refreshRef.current = undefined;
      earlierRef.current = undefined;
      reads.cancel();
      fallback?.stop();
      load.cancelWaiting?.(device, query);
      if (earlierQuery) load.cancelWaiting?.(device, earlierQuery);
    };
  }, [active, device, load, session, share, kept, keptKey, live, sharedReports]);
  useEffect(() => {
    const before = previous.current;
    previous.current = { revision, immediateRevision, confirmedReply };
    const accepted = confirmedReply !== undefined && before.confirmedReply !== confirmedReply;
    if (!accepted && before.revision === revision && before.immediateRevision === immediateRevision) return;
    refreshRef.current?.(before.immediateRevision === immediateRevision);
  }, [revision, immediateRevision, confirmedReply]);
  const shown = revoked ? undefined : report;
  const status: ReportStatus = shown
    ? 'ready'
    : !share
    ? 'off'
    : failure
    ? 'failed'
    : 'loading';
  return {
    report: shown,
    status,
    clockProblem: share && failure === 'request-time' ? REQUEST_TIME_ERROR : undefined,
    retry: () => refreshRef.current?.(),
    loadEarlier: share && active && session ? () => earlierRef.current?.() : undefined,
    readingEarlier: share && earlierState === 'loading',
    earlierProblem: share && (earlierState === 'request-time' ? REQUEST_TIME_ERROR :
      earlierState === 'unavailable' ? 'Could not load earlier messages.' : undefined),
  };
}

function resetCountdown(at: number, now = Date.now()): string {
  const minutes = Math.ceil((at - now) / 60_000);
  if (minutes <= 0) return 'reset due';
  const hours = Math.floor(minutes / 60);
  const days = Math.floor(hours / 24);
  if (days) return `resets in ${days}d ${hours % 24}h`;
  if (hours) return `resets in ${hours}h ${minutes % 60}m`;
  return `resets in ${minutes}m`;
}

export function UsageReadings({
  readings,
  end,
}: {
  readings?: string[];
  end?: boolean;
}) {
  const { s } = useTheme();
  return (
    <View style={[styles.readings, end && styles.end]}>
      {(readings?.length ? readings : ['Not reported']).map((line, index) => (
        <Text key={index} selectable style={[s.meta, end && styles.endText]}>
          {line}
        </Text>
      ))}
    </View>
  );
}

export function AccountLimits({ limits }: { limits: PhoneUsage['limits'] }) {
  const { s } = useTheme();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(timer);
  }, []);
  return (
    <View style={styles.readings}>
      {limits.map((limit, index) => (
        <Text key={index} style={s.meta}>
          {limit.label}{' '}
          <Text style={s.strong}>
            {Number(limit.usedPercent.toFixed(1))}% used
          </Text>
          {limit.resetsAt ? ` · ${resetCountdown(limit.resetsAt, now)}` : ''}
        </Text>
      ))}
    </View>
  );
}

const styles = StyleSheet.create({
  readings: { gap: 3 },
  end: { alignItems: 'flex-end' },
  endText: { textAlign: 'right' },
});
