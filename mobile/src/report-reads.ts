import { requestTimeMessage } from '../../src/shared/reach-time';
import type { PhoneQuery, PhoneReport } from './phone-report';
import { isAppVisible } from './refresh';
import type { LoadReport } from './ReportUsage';

/** Give older hosts time to finish sending their previous answer. */
const REST_MS = 250;
/** An older host can turn away a read immediately while it is still sending an answer. */
const TURNED_AWAY_MS = 4_000;
const AGAIN_MS = 600;
const MAX_ACTIVE_READS = 2;

export class ReportReadCanceled extends Error {
  constructor() {
    super('Report read canceled.');
  }
}

type ReadLine = {
  active: number;
  waiting: Map<string, {
    send(queuesReports: boolean): Promise<void>;
    cancel(): void;
  }>;
};

const lineOf = (device: string, query: PhoneQuery) => `${device}\n${query.kind}`;
const questionOf = (device: string, query: PhoneQuery) =>
  query.kind === 'session'
    ? JSON.stringify([device, query.kind, query.task, query.view, query.older?.session, query.older?.recorded, query.older?.before])
    : JSON.stringify([device, query.kind]);

const pause = (ms: number) =>
  new Promise<void>(resolve => setTimeout(resolve, ms));

/**
 * A page can join the read its press started. Hosts with a report queue can take a second read while a reply is in flight.
 * Older hosts read one at a time and need a pause before a queued read and a retry if they turn it away quickly.
 */
export function shareReads(read: LoadReport, queuesReports?: (device: string) => boolean): LoadReport {
  const asked = new Map<string, Promise<PhoneReport>>();
  const lines = new Map<string, ReadLine>();

  function sendWaiting(device: string, key: string, line: ReadLine) {
    const canQueue = queuesReports?.(device) === true;
    const limit = canQueue ? MAX_ACTIVE_READS : 1;
    while (line.waiting.size && line.active < limit) {
      const [question, next] = line.waiting.entries().next().value!;
      line.waiting.delete(question);
      line.active++;
      void next.send(canQueue).then(() => {
        line.active--;
        if (!line.active && !line.waiting.size) lines.delete(key);
        else sendWaiting(device, key, line);
      });
    }
  }

  function load(device: string, query: PhoneQuery) {
    const question = questionOf(device, query);
    const same = asked.get(question);
    if (same) return same;
    const key = lineOf(device, query);
    const line: ReadLine = lines.get(key) ?? { active: 0, waiting: new Map() };
    lines.set(key, line);
    const waited = line.active > 0 || line.waiting.size > 0;
    const attempt = () => {
      if (!isAppVisible()) throw new ReportReadCanceled();
      return read(device, query);
    };
    const send = async (canQueue: boolean) => {
      if (!waited || canQueue) return attempt();
      await pause(REST_MS);
      const started = Date.now();
      try {
        return await attempt();
      } catch (failure) {
        if (failure instanceof ReportReadCanceled || requestTimeMessage(failure) || Date.now() - started > TURNED_AWAY_MS)
          throw failure;
        await pause(AGAIN_MS);
        return attempt();
      }
    };
    const answer = new Promise<PhoneReport>((resolve, reject) => {
      line.waiting.set(question, {
        send: canQueue => send(canQueue).then(resolve, reject),
        cancel: () => reject(new ReportReadCanceled()),
      });
    });
    asked.set(question, answer);
    const clear = () => {
      if (asked.get(question) === answer) asked.delete(question);
    };
    void answer.then(clear, clear);
    sendWaiting(device, key, line);
    return answer;
  }

  function cancelWaiting(device: string, query: PhoneQuery) {
    const line = lines.get(lineOf(device, query));
    const question = questionOf(device, query);
    const waiting = line?.waiting.get(question);
    if (!line || !waiting) return;
    line.waiting.delete(question);
    asked.delete(question);
    waiting.cancel();
  }

  return Object.assign(load, { cancelWaiting });
}
