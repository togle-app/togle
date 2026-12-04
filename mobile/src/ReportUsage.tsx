import React, { useEffect, useRef, useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import { REQUEST_TIME_ERROR, coalesceChatReads, requestTimeMessage } from '../../src/shared/reach-time';
import type { Device } from './device-client';
import type { PhoneQuery, PhoneReport, PhoneUsage } from './phone-report';
import { isAppVisible, refreshWhileVisible } from './refresh';
import { ReportReadCanceled } from './report-reads';
import { useTheme } from './ui';

export type LoadReport = {
  (device: string, query: PhoneQuery): Promise<PhoneReport>;
  cancelWaiting?(device: string, query: PhoneQuery): void;
};

/**
 * Reports kept in memory so a place can open with what was read last. The workspace removes reports a computer stops sharing.
 */
export type KeptReports = Map<string, {
  report: PhoneReport;
  lastRead?: { revision: string; at: number };
}>;
const KEPT_MOST = 12;
const CHAT_REOPEN_FRESH_MS = 1_000;

export const reportKey = (device: string, session?: string) =>
  JSON.stringify([device, session ?? '']);

export function keepReport(
  kept: KeptReports,
  key: string,
  report: PhoneReport,
  revision?: string,
) {
  // The preview and the open conversation can both receive the same reply.
  const cached = kept.get(key);
  kept.delete(key);
  kept.set(key, cached?.report === report ? cached : {
    report,
    lastRead: revision === undefined ? undefined : { revision, at: Date.now() },
  });
  for (const oldest of kept.keys()) {
    if (kept.size <= KEPT_MOST) break;
    kept.delete(oldest);
  }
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
  kept?: KeptReports,
  immediateRevision?: string,
  confirmedReply?: string,
) {
  const keptKey = reportKey(host.device, session);
  const [report, setReport] = useState(() => kept?.get(keptKey)?.report);
  const [failure, setFailure] = useState<'unavailable' | 'request-time'>();
  const refreshRef = useRef<((coalesce?: boolean) => void) | undefined>(undefined);
  const summary = { revision, immediateRevision, confirmedReply };
  const latest = useRef(summary);
  latest.current = summary;
  const previous = useRef(summary);
  const confirmed = host.online && !host.tasksPending;
  const revoked = confirmed && (host.phoneReports !== true ||
    (session !== undefined && !host.tasks.some(task =>
      task.key === session && (task.mine || (host.role === 'server' && task.canRead === true)))));
  const share = confirmed && !revoked;
  const device = host.device;
  useEffect(() => {
    if (!revoked) return;
    kept?.delete(keptKey);
    setReport(undefined);
    setFailure(undefined);
  }, [revoked, kept, keptKey]);
  useEffect(() => {
    if (!share || !active) return;

    previous.current = latest.current;
    const query: PhoneQuery = session
      ? { kind: 'session', task: session, view: 'chat' }
      : { kind: 'usage' };
    let viewing = true;
    let pending = false;
    let reread: 'requested' | 'after-failure' | undefined;
    const refresh = (scheduled = false) => {
      if (!viewing || !isAppVisible()) return;
      if (pending) {
        reread = scheduled ? reread ?? 'after-failure' : 'requested';
        return;
      }
      pending = true;
      reread = undefined;
      const requestedRevision = latest.current.revision;
      load(device, query)
        .then(value => {
          if (!viewing) return;
          if (kept) keepReport(kept, keptKey, value, requestedRevision);
          if (value.kind === 'session' && value.livePreview) reread = 'requested';
          else if (reread === 'after-failure') reread = undefined;
          fallback.reset();
          setReport(value);
          setFailure(undefined);
        })
        .catch(error => {
          if (!viewing || error instanceof ReportReadCanceled) return;
          setFailure(requestTimeMessage(error) ? 'request-time' : 'unavailable');
        })
        .finally(() => {
          pending = false;
          if (reread) refresh();
        });
    };
    const reads = coalesceChatReads(refresh);
    refreshRef.current = reads.request;
    const cached = kept?.get(keptKey);
    const lastRead = cached?.lastRead;
    const age = lastRead ? Date.now() - lastRead.at : Infinity;
    const reuse = query.kind === 'session' && !previous.current.confirmedReply && kept && cached &&
      lastRead?.revision === previous.current.revision && age >= 0 && age < CHAT_REOPEN_FRESH_MS;
    if (reuse) {
      keepReport(kept, keptKey, cached.report);
      setReport(cached.report);
      setFailure(undefined);
    }
    // Reconcile a quiet conversation after a minute, or account limits after three.
    const fallback = refreshWhileVisible(scheduled => {
      if (scheduled) refresh(true);
      else reads.request();
    }, session ? 60_000 : 180_000, !reuse || (cached.report.kind === 'session' && cached.report.livePreview === true));
    return () => {
      viewing = false;
      refreshRef.current = undefined;
      reads.cancel();
      fallback.stop();
      load.cancelWaiting?.(device, query);
    };
  }, [active, device, load, session, share, kept, keptKey]);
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
