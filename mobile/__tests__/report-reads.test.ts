import { REQUEST_TIME_ERROR } from '../../src/shared/reach-time';
import type { PhoneQuery, PhoneReport } from '../src/phone-report';
import { shareReads } from '../src/report-reads';

type Read = {
  device: string;
  query: PhoneQuery;
  /** The host's answer: a report, or nothing ("That report is unavailable."). */
  answer(report?: PhoneReport): void;
};

/** A stand-in for the connection: every read waits until the test answers it. */
function connection() {
  const reads: Read[] = [];
  const read = jest.fn(
    (device: string, query: PhoneQuery) =>
      new Promise<PhoneReport>((resolve, reject) => {
        reads.push({
          device,
          query,
          answer: report =>
            report
              ? resolve(report)
              : reject(new Error('That report is unavailable.')),
        });
      }),
  );
  return { reads, read, load: shareReads(read) };
}

const session = (task: string): PhoneQuery => ({
  kind: 'session',
  task,
  view: 'chat',
});
const report = (task: string) =>
  ({ kind: 'session', task, activity: [] } as unknown as PhoneReport);
/** Lets what follows an answer run. */
const settle = () => jest.advanceTimersByTimeAsync(0);

beforeEach(() => {
  jest.useFakeTimers();
});
afterEach(() => {
  jest.useRealTimers();
});

test('a page that opens joins the read its press started', async () => {
  const { reads, read, load } = connection();
  // A finger on the session asks; the page that opens asks the same, in its own words.
  const pressed = load('pc', session('a'));
  const opened = load('pc', { view: 'chat', task: 'a', kind: 'session' });
  expect(read).toHaveBeenCalledTimes(1);

  reads[0].answer(report('a'));
  await expect(pressed).resolves.toEqual(report('a'));
  await expect(opened).resolves.toEqual(report('a'));

  // Answered: the same question asked later is read again, not remembered.
  await settle();
  load('pc', session('a')).catch(() => {});
  expect(read).toHaveBeenCalledTimes(2);
});

test('a recent Chat read and an earlier page for the same session have distinct replies', async () => {
  const { reads, read } = connection();
  const load = shareReads(read, () => true);
  const recent = session('a');
  const older: PhoneQuery = { kind: 'session', task: 'a', view: 'chat',
    older: { session: 's'.repeat(43), recorded: true, before: 'b'.repeat(43) } };
  const latestReply = load('pc', recent);
  const pageReply = load('pc', older);
  expect(load('pc', older)).toBe(pageReply);
  expect(reads.map(item => item.query)).toEqual([recent, older]);

  const page = report('a');
  reads[1].answer(page);
  await expect(pageReply).resolves.toBe(page);
  const latest = report('a');
  reads[0].answer(latest);
  await expect(latestReply).resolves.toBe(latest);
});

test('different conversations on one computer are asked one after the other, with a moment between', async () => {
  const { reads, read, load } = connection();
  const first = load('pc', session('a'));
  const second = load('pc', session('b'));
  const third = load('pc', session('c'));
  expect(reads.map(one => one.query)).toEqual([session('a')]);

  reads[0].answer(report('a'));
  await expect(first).resolves.toEqual(report('a'));
  await jest.advanceTimersByTimeAsync(249);
  expect(read).toHaveBeenCalledTimes(1);
  await jest.advanceTimersByTimeAsync(1);
  expect(reads.map(one => one.query)).toEqual([session('a'), session('b')]);

  reads[1].answer(report('b'));
  await expect(second).resolves.toEqual(report('b'));
  await jest.advanceTimersByTimeAsync(250);
  expect(reads.map(one => one.query)).toEqual([
    session('a'),
    session('b'),
    session('c'),
  ]);
  reads[2].answer(report('c'));
  await expect(third).resolves.toEqual(report('c'));
});

test('another kind of question, or another computer, does not wait', async () => {
  const { reads, load } = connection();
  load('pc', session('a')).catch(() => {});
  load('pc', { kind: 'usage' }).catch(() => {});
  load('laptop', session('a')).catch(() => {});
  expect(reads.map(one => [one.device, one.query.kind])).toEqual([
    ['pc', 'session'],
    ['pc', 'usage'],
    ['laptop', 'session'],
  ]);
});

test('a host with a report queue can answer the next chat while the first reply is held', async () => {
  const { reads, read } = connection();
  const load = shareReads(read, device => device === 'pc');
  const first = load('pc', session('a'));
  const second = load('pc', session('b'));
  const failed = expect(load('pc', session('c'))).rejects.toThrow('unavailable');
  expect(load('pc', session('b'))).toBe(second);
  expect(reads.map(one => one.query)).toEqual([session('a'), session('b')]);

  reads[1].answer(report('b'));
  await expect(second).resolves.toEqual(report('b'));
  await settle();
  expect(reads.map(one => one.query)).toEqual([session('a'), session('b'), session('c')]);
  reads[2].answer();
  await failed;
  await jest.advanceTimersByTimeAsync(600);
  expect(read).toHaveBeenCalledTimes(3);

  reads[0].answer(report('a'));
  await expect(first).resolves.toEqual(report('a'));
});

test('a read that failed does not hold up the next one', async () => {
  const { reads, read, load } = connection();
  const first = load('pc', session('a'));
  const second = load('pc', session('b'));
  reads[0].answer();
  await expect(first).rejects.toThrow('unavailable');
  await jest.advanceTimersByTimeAsync(250);
  expect(read).toHaveBeenCalledTimes(2);
  reads[1].answer(report('b'));
  await expect(second).resolves.toEqual(report('b'));
});

test('a question that waited its turn and is turned away at once is asked once more', async () => {
  const { reads, read, load } = connection();
  const first = load('pc', session('a'));
  const second = load('pc', session('b'));
  reads[0].answer(report('a'));
  await first;
  await jest.advanceTimersByTimeAsync(250);
  // The host was still closing the first read and answered the second with nothing.
  reads[1].answer();
  await jest.advanceTimersByTimeAsync(599);
  expect(read).toHaveBeenCalledTimes(2);
  await jest.advanceTimersByTimeAsync(1);
  expect(reads.map(one => one.query)).toEqual([
    session('a'),
    session('b'),
    session('b'),
  ]);
  reads[2].answer(report('b'));
  await expect(second).resolves.toEqual(report('b'));
});

test('a clock difference is reported without repeating the queued read', async () => {
  const read = jest.fn().mockResolvedValueOnce(report('a')).mockRejectedValue(new Error(REQUEST_TIME_ERROR));
  const load = shareReads(read);
  const first = load('pc', session('a'));
  const second = expect(load('pc', session('b'))).rejects.toThrow(REQUEST_TIME_ERROR);
  await first;
  await jest.advanceTimersByTimeAsync(850);
  await second;
  expect(read).toHaveBeenCalledTimes(2);
});

test('a question that got no answer in time is not asked again, and neither is the first in line', async () => {
  const { reads, read, load } = connection();
  // The first in line, turned away at once: that is the host's answer.
  const alone = load('pc', session('a'));
  reads[0].answer();
  await expect(alone).rejects.toThrow('unavailable');
  await jest.advanceTimersByTimeAsync(5_000);
  expect(read).toHaveBeenCalledTimes(1);

  // One that waited its turn and then went unanswered for a long time.
  const first = load('pc', session('b'));
  const second = load('pc', session('c'));
  second.catch(() => {});
  reads[1].answer(report('b'));
  await first;
  await jest.advanceTimersByTimeAsync(250);
  expect(read).toHaveBeenCalledTimes(3);
  await jest.advanceTimersByTimeAsync(15_000);
  reads[2].answer();
  await expect(second).rejects.toThrow('unavailable');
  await jest.advanceTimersByTimeAsync(5_000);
  expect(read).toHaveBeenCalledTimes(3);
});

test('a connection that is closed fails the question and leaves the line free', async () => {
  let open = false;
  const read = jest.fn(async (_device: string, query: PhoneQuery) => {
    if (!open) throw new Error('The device connection is closed.');
    return report(query.kind === 'session' ? query.task : 'usage');
  });
  const load = shareReads(read);
  await expect(load('pc', session('a'))).rejects.toThrow('closed');
  open = true;
  await settle();
  await expect(load('pc', session('a'))).resolves.toEqual(report('a'));
});
