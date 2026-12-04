import { requestTimeMessage } from '../../src/shared/reach-time';
import type { PhoneQuery, PhoneReport } from './phone-report';
import type { LoadReport } from './ReportUsage';

/** Give older hosts time to finish sending their previous answer. */
const REST_MS = 250;
/** An older host can turn away a read immediately while it is still sending an answer. */
const TURNED_AWAY_MS = 4_000;
const AGAIN_MS = 600;
const MAX_ACTIVE_READS = 2;

type ReadLine = {
  active: number;
  waiting: ((queuesReports: boolean) => Promise<void>)[];
};

const questionOf = (query: PhoneQuery) =>
  query.kind === 'session'
    ? `session\n${query.task}\n${query.view ?? ''}`
    : 'usage';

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
    while (line.waiting.length && line.active < limit) {
      const start = line.waiting.shift()!;
      line.active++;
      void start(canQueue).then(() => {
        line.active--;
        if (!line.active && !line.waiting.length) lines.delete(key);
        else sendWaiting(device, key, line);
      });
    }
  }

  return (device, query) => {
    const question = device + '\n' + questionOf(query);
    const same = asked.get(question);
    if (same) return same;
    const key = device + '\n' + query.kind;
    const line = lines.get(key) ?? { active: 0, waiting: [] };
    lines.set(key, line);
    const waited = line.active > 0 || line.waiting.length > 0;
    const send = async (canQueue: boolean) => {
      if (!waited || canQueue) return read(device, query);
      await pause(REST_MS);
      const started = Date.now();
      try {
        return await read(device, query);
      } catch (failure) {
        if (requestTimeMessage(failure) || Date.now() - started > TURNED_AWAY_MS)
          throw failure;
        await pause(AGAIN_MS);
        return read(device, query);
      }
    };
    const answer = new Promise<PhoneReport>((resolve, reject) => {
      line.waiting.push(canQueue => send(canQueue).then(resolve, reject));
    });
    asked.set(question, answer);
    const clear = () => { asked.delete(question); };
    void answer.then(clear, clear);
    sendWaiting(device, key, line);
    return answer;
  };
}
