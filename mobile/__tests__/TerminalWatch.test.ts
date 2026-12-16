import type {
  RemoteTerminalFrame,
  RemoteTerminalRequest,
} from '../../src/shared/remote-terminal';
import {
  TerminalWatch,
  type TerminalNote,
  type TerminalReach,
} from '../device-core/terminal-watch';

type Request = Extract<TerminalNote, { kind: 'terminal-request' }>;

const SIZE = { cols: 52, rows: 40 };
const lease = (letter: string) => letter.repeat(22);
let sent: Request[];
let reach: TerminalReach;
let reachable: boolean;
let watch: TerminalWatch;
let close: () => void;
let shown: string[];
let drawing: Promise<void>;
const viewer = {
  draw: jest.fn(({ data, reset }: { data: string; reset?: true }) => {
    shown.push(reset ? `[${data}]` : data);
    return drawing;
  }),
  waiting: jest.fn(),
  ended: jest.fn(),
};

beforeEach(() => {
  jest.useFakeTimers();
  jest.clearAllMocks();
  sent = [];
  shown = [];
  reach = 'ready';
  reachable = true;
  drawing = Promise.resolve();
  let ids = 0;
  watch = new TerminalWatch(
    async (_device, note) => {
      if (!reachable) throw new Error('offline');
      sent.push(note as Request);
    },
    () => 1,
    () => String(++ids).padStart(22, 'n'),
  );
  close = watch.open({
    device: 'studio',
    task: 'one',
    size: SIZE,
    viewer,
    reach: () => reach,
  });
});
afterEach(() => {
  close();
  jest.useRealTimers();
});

const settle = () => jest.advanceTimersByTimeAsync(0);
const last = <Op extends RemoteTerminalRequest['op']>(op: Op) =>
  sent.filter(note => note.request.op === op).pop()! as Request & {
    request: Extract<RemoteTerminalRequest, { op: Op }>;
  };
const count = (op: RemoteTerminalRequest['op']) =>
  sent.filter(note => note.request.op === op).length;
async function answer(
  op: RemoteTerminalRequest['op'],
  frame: Partial<RemoteTerminalFrame>,
  device = 'studio',
) {
  watch.receive(device, {
    kind: 'terminal-response',
    id: last(op).id,
    frame: { lease: lease('a'), data: '', next: 0, end: 0, ...frame },
  });
  await settle();
}
async function print(
  data: string,
  next: number,
  more: Partial<RemoteTerminalFrame> = {},
  device = 'studio',
) {
  watch.receive(device, {
    kind: 'terminal-output',
    frame: { lease: lease('a'), data, next, end: next, ...more },
  });
  await settle();
}
/** The computer opens it with a screen that stands for the first 100 characters. */
async function opened(letter = 'a') {
  await answer('open', {
    lease: lease(letter),
    data: 'screen',
    next: 100,
    end: 100,
    reset: true,
    size: SIZE,
  });
  await answer('watch', { lease: lease(letter), next: 100, end: 100 });
}

test('it asks for the screen, follows it, and says how far it has drawn', async () => {
  expect(last('open').request).toEqual({
    op: 'open',
    task: 'one',
    size: SIZE,
    outputReceipts: true,
    screenCompression: true,
  });
  await opened();
  expect(last('watch').request).toEqual({
    op: 'watch',
    lease: lease('a'),
    from: 100,
  });
  await print('abc', 103);
  expect(shown).toEqual(['[screen]', 'abc']);
  await jest.advanceTimersByTimeAsync(40);
  expect(last('receipt').request).toEqual({
    op: 'receipt',
    lease: lease('a'),
    from: 103,
  });
  // It never asks for anything that types, resizes or reads.
  expect(new Set(sent.map(note => note.request.op))).toEqual(
    new Set(['open', 'watch', 'receipt']),
  );
  await jest.advanceTimersByTimeAsync(3000);
  expect(last('keep').request).toEqual({
    op: 'keep',
    lease: lease('a'),
    from: 103,
  });
});

test('parts are drawn once and in order, however they arrive', async () => {
  await opened();
  await print('abc', 103);
  await print('abc', 103);
  // The second part overtakes the first one.
  await print('ghi', 109);
  expect(shown).toEqual(['[screen]', 'abc']);
  await print('def', 106);
  expect(shown).toEqual(['[screen]', 'abc', 'def', 'ghi']);
  // A part sent again can hold more than what was missing.
  await print('ghijkl', 112);
  expect(shown[shown.length - 1]).toBe('jkl');
});

test('a lost part is asked for with the next keep, and a whole screen ends the gap', async () => {
  await opened();
  await print('ghi', 109);
  expect(shown).toEqual(['[screen]']);
  await jest.advanceTimersByTimeAsync(1100);
  expect(last('keep').request).toMatchObject({ from: 100 });
  await print('new', 109, { reset: true, size: SIZE });
  await print('jkl', 112);
  expect(shown).toEqual(['[screen]', '[new]', 'jkl']);
});

test('a slow phone says so, and is not asked to draw what came for an earlier look', async () => {
  let done = () => {};
  await opened();
  drawing = new Promise(resolve => {
    done = resolve;
  });
  await print('abc', 103);
  await print('def', 106);
  expect(shown).toEqual(['[screen]', 'abc']);
  await jest.advanceTimersByTimeAsync(3000);
  expect(last('keep').request).toEqual({
    op: 'keep',
    lease: lease('a'),
    from: 100,
    queued: true,
  });
  reach = 'waiting';
  watch.check();
  expect(last('close').request).toEqual({ op: 'close', lease: lease('a') });
  expect(viewer.waiting).toHaveBeenCalledTimes(1);
  done();
  await settle();
  expect(shown).toEqual(['[screen]', 'abc']);
});

test('only the device that was asked, with the lease it gave, can draw', async () => {
  await answer('open', { data: 'other', reset: true, size: SIZE }, 'laptop');
  expect(shown).toEqual([]);
  await opened();
  await print('x', 101, {}, 'laptop');
  await print('x', 101, { lease: lease('b') });
  await print('x', -1);
  expect(shown).toEqual(['[screen]']);
});

test('what the computer refuses is said. It is not asked again', async () => {
  watch.receive('studio', {
    kind: 'terminal-response',
    id: last('open').id,
    error: 'This terminal is closed on the computer.',
  });
  await settle();
  expect(viewer.ended.mock.calls).toEqual([
    ['This terminal is closed on the computer.'],
  ]);
  await jest.advanceTimersByTimeAsync(60_000);
  expect(count('open')).toBe(1);
});

test('a broken connection is tried again with growing pauses, and opens afresh', async () => {
  await opened();
  reachable = false;
  // The next keep cannot be sent. Then each try fails at once.
  await jest.advanceTimersByTimeAsync(3000);
  expect(viewer.waiting).toHaveBeenCalledTimes(1);
  await jest.advanceTimersByTimeAsync(1);
  await jest.advanceTimersByTimeAsync(999);
  expect(viewer.waiting).toHaveBeenCalledTimes(2);
  await jest.advanceTimersByTimeAsync(1);
  expect(viewer.waiting).toHaveBeenCalledTimes(3);
  await jest.advanceTimersByTimeAsync(2999);
  expect(viewer.waiting).toHaveBeenCalledTimes(3);
  await jest.advanceTimersByTimeAsync(1);
  expect(viewer.waiting).toHaveBeenCalledTimes(4);
  reachable = true;
  await jest.advanceTimersByTimeAsync(5000);
  expect(count('open')).toBe(2);
  await opened('b');
  await print('old', 103);
  await print('new', 103, { lease: lease('b') });
  expect(shown).toEqual(['[screen]', '[screen]', 'new']);
  expect(viewer.ended).not.toHaveBeenCalled();
});

test('it waits for the connection, starts with it, and ends when the terminal is gone', async () => {
  close();
  reach = 'waiting';
  sent = [];
  viewer.waiting.mockClear();
  close = watch.open({
    device: 'studio',
    task: 'one',
    size: SIZE,
    viewer,
    reach: () => reach,
  });
  expect(viewer.waiting).toHaveBeenCalledTimes(1);
  expect(sent).toEqual([]);
  reach = 'ready';
  watch.check();
  watch.check();
  await settle();
  expect(count('open')).toBe(1);
  await opened();
  reach = 'gone';
  watch.check();
  expect(viewer.ended.mock.calls).toEqual([['This terminal is closed.']]);
  expect(last('close').request).toEqual({ op: 'close', lease: lease('a') });
});

test('a phone looks at one terminal at a time, and lets go of one that opens too late', async () => {
  const first = last('open');
  const again = watch.open({
    device: 'studio',
    task: 'two',
    size: SIZE,
    viewer,
    reach: () => reach,
  });
  await settle();
  watch.receive('studio', {
    kind: 'terminal-response',
    id: first.id,
    frame: { lease: lease('a'), data: 'one', next: 3, end: 3, reset: true },
  });
  await settle();
  expect(shown).toEqual([]);
  expect(last('close').request).toEqual({ op: 'close', lease: lease('a') });
  await opened('b');
  expect(shown).toEqual(['[screen]']);
  // The first look is over already. Ending it again does not end the second.
  close();
  expect(count('close')).toBe(1);
  again();
  expect(last('close').request).toEqual({ op: 'close', lease: lease('b') });
});

test('a part that the view cannot take opens the terminal afresh', async () => {
  await opened();
  viewer.draw.mockRejectedValueOnce(new Error('no view'));
  await print('abc', 103);
  expect(viewer.waiting).toHaveBeenCalledTimes(1);
  await settle();
  expect(count('open')).toBe(2);
});
