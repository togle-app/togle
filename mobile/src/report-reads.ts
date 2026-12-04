import { requestTimeMessage } from '../../src/shared/reach-time';
import type { PhoneQuery, PhoneReport } from './phone-report';
import type { LoadReport } from './ReportUsage';

/** Give older hosts time to finish sending their previous answer. */
const REST_MS = 250;
/** An older host can turn away a read immediately while it is still sending an answer. */
const TURNED_AWAY_MS = 4_000;
const AGAIN_MS = 600;

const questionOf = (query: PhoneQuery) =>
  query.kind === 'session'
    ? `session\n${query.task}\n${query.view ?? ''}`
    : 'usage';

const pause = (ms: number) =>
  new Promise<void>(resolve => setTimeout(resolve, ms));

/**
 * A page can join the read its press started. Different reads of the same kind to one host run in order.
 * Older hosts need a pause between reads and one retry if they turn a queued read away quickly.
 */
export function shareReads(read: LoadReport, queuesReports?: (device: string) => boolean): LoadReport {
  const asked = new Map<string, Promise<PhoneReport>>();
  const lines = new Map<string, Promise<void>>();
  return (device, query) => {
    const question = device + '\n' + questionOf(query);
    const same = asked.get(question);
    if (same) return same;
    const line = device + '\n' + query.kind;
    const before = lines.get(line);
    const answer = (async () => {
      if (!before) return read(device, query);
      await before;
      if (queuesReports?.(device)) return read(device, query);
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
    })();
    const done = answer.then(
      () => undefined,
      () => undefined,
    );
    asked.set(question, answer);
    lines.set(line, done);
    done.then(() => {
      if (asked.get(question) === answer) asked.delete(question);
      if (lines.get(line) === done) lines.delete(line);
    });
    return answer;
  };
}
