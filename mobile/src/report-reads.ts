import { requestTimeMessage } from '../../src/shared/reach-time';
import type { PhoneQuery, PhoneReport } from './phone-report';
import type { LoadReport } from './ReportUsage';

/** How long the next question to a host waits after the one before it was answered: the host is still closing that one. */
const REST_MS = 250;
/** A question that waited its turn and was answered with nothing this soon was turned away, not left unanswered. */
const TURNED_AWAY_MS = 4_000;
/** It is asked once more after this long. */
const AGAIN_MS = 600;

const questionOf = (query: PhoneQuery) =>
  query.kind === 'session'
    ? `session\n${query.task}\n${query.view ?? ''}`
    : 'usage';

const pause = (ms: number) =>
  new Promise<void>(resolve => setTimeout(resolve, ms));

/**
 * A host reads one report of a kind for a device at a time, and answers a second one asked meanwhile with nothing.
 * Over a real connection that second one was the page itself: a finger on a session asks for its conversation, the
 * page that opens asks again, and was told "unavailable" while the first answer was on its way.
 *
 * So the same question asked twice shares one read: the page joins the read its press started. Different questions of
 * a kind to one host go one after the other, with a moment between them, and one that is still turned away is asked
 * once more. Questions of another kind, or to another host, do not wait.
 */
export function shareReads(read: LoadReport): LoadReport {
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
