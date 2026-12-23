import type { PhoneActivity, PhoneQueue } from '../src/phone-report';
import { activityKey, unplaced, type SentMessage } from '../src/sent';

const you = (id: number, text: string): PhoneActivity => ({
  kind: 'you',
  id,
  text,
});
const agent = (id: number, text: string): PhoneActivity => ({
  kind: 'agent',
  id,
  text,
});
const message = (
  id: string,
  text: string,
  phase: SentMessage['phase'],
  known: PhoneActivity[] = [],
): SentMessage => ({
  id,
  text,
  at: 1,
  known: known.map(activityKey),
  phase,
});
const queue = (...messages: string[]): PhoneQueue => ({
  revision: 'A'.repeat(43),
  canSend: false,
  messages,
});
const ids = (list: SentMessage[]) => list.map(item => item.id);

test.each([
  'Claude Code did not confirm the reply. Check Terminal before sending it again.',
  'Codex did not confirm your message. Check Terminal before sending again.',
])('a late Enter resolves only with a fresh, confirmed reply (%s)', error => {
  const pending = { ...message('a', 'Review\nboth', 'failed'), at: 600_000, error };
  const old = { ...you(1, 'Review both'), at: 10_000 };
  const temporary = { ...you(2, 'Review both'), at: 600_001, delivery: 'sent' as const };
  expect(ids(unplaced([pending], [old, temporary]))).toEqual(['a']);
  expect(unplaced([pending], [old, { ...you(3, 'Review both'), at: 720_000 }])).toEqual([]);
});

test('a sent message keeps its own card until the conversation shows its words in a new line', () => {
  const before = [you(1, 'Run the tests'), agent(2, 'They pass.')];
  const sent = [message('a', 'Run the tests', 'sent', before)];
  // The same words were said before it was sent: that older line is not this message.
  expect(ids(unplaced(sent, before))).toEqual(['a']);
  expect(ids(unplaced(sent, [...before, you(3, 'Run  the\ntests')]))).toEqual(
    [],
  );
});

test('two messages with the same words need a line each', () => {
  const sent = [
    message('a', 'again', 'sent'),
    message('b', 'again', 'sending'),
  ];
  expect(ids(unplaced(sent, [you(1, 'again')]))).toEqual(['b']);
  expect(ids(unplaced(sent, [you(1, 'again'), you(2, 'again')]))).toEqual([]);
});

test('a message the agent holds in its queue is shown there and not twice', () => {
  const long = 'Check both routes. '.repeat(30).trim();
  const sent = [message('a', long, 'queued')];
  expect(ids(unplaced(sent, []))).toEqual(['a']);
  // The queue shows the first few hundred characters of a long message.
  expect(ids(unplaced(sent, [], queue(long.slice(0, 319) + '…')))).toEqual([]);
  expect(ids(unplaced(sent, [], queue('Something else')))).toEqual(['a']);
  // It is in the agent's queue, not in the conversation: a new line of yours with other words is not it.
  expect(
    ids(unplaced(sent, [you(3, 'Something typed at the computer')])),
  ).toEqual(['a']);
});

test('a confirmed message matches its redacted host echo, and unrelated desktop messages stay separate', () => {
  const taken = [message('a', 'the password=hunter2-long', 'sent')];
  const record = [you(7, 'the password=••••')];
  expect(ids(unplaced(taken, record))).toEqual([]);
  expect(unplaced(taken, [you(8, 'typed on the desktop')])).toBe(taken);
});

test('a reply containing an environment credential matches the redacted host echo', () => {
  const text = 'Use DB_PASSWORD="sample words" REGION=eu';
  const sent = [message('a', text, 'sent')];
  expect(ids(unplaced(sent, [you(8, 'Use DB_PASSWORD=•••• REGION=eu')]))).toEqual([]);
  expect(ids(unplaced(sent, [you(8, text)]))).toEqual([]);
  expect(ids(unplaced([message('a', text, 'queued')], [], queue(text)))).toEqual([]);
  expect(ids(unplaced([message('b', 'The checks pass 1024 tests', 'sent')], [you(9, 'The checks pass 1024 tests')]))).toEqual([]);
});

test('a claimed echo or queue slot stays claimed when pending cards render again', () => {
  const pending = [message('a', 'again', 'queued'), message('b', 'again', 'queued')];
  const echo = [you(1, 'again')];
  const afterEcho = unplaced(pending, echo);
  expect(ids(afterEcho)).toEqual(['b']);
  expect(unplaced(afterEcho, echo)).toBe(afterEcho);
  const first = queue('again');
  const afterQueue = unplaced(pending, [], first);
  expect(ids(afterQueue)).toEqual(['b']);
  expect(unplaced(afterQueue, [], first)).toBe(afterQueue);
  expect(unplaced(afterQueue, [], queue('again', 'again'))).toEqual([]);
  expect(unplaced(pending, [], queue('ag'))).toBe(pending);
});

test('a message marked as not sent that arrived after all is no longer shown as failed', () => {
  const sent = [message('a', 'say ok', 'failed')];
  expect(ids(unplaced(sent, [you(4, 'say ok')]))).toEqual([]);
});
