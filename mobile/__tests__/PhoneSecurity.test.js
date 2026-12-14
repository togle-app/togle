import { EventEmitter } from 'node:events';
import { createHash } from 'node:crypto';
import { readChatPicture } from '../../src/shared/attachment-read';
import { readDeviceNote } from '../../src/shared/device-note';
import { Bytes } from '../device-core/bytes.mjs';
import { createPhoneClient } from '../device-core/native-client.mjs';
import { canUsePhoneChat, readTaskSummaries } from '../device-core/task-summaries';
import { taskReportToken } from '../../src/shared/task-changes';

let mockReach;
const mockLink = jest.fn();
jest.mock('../device-core/reach', () => ({
  Reach: class {
    constructor() { return mockReach; }
  },
}));
jest.mock('../device-core/link', () => ({
  CourierLink: (...args) => mockLink(...args),
  CourierError: class extends Error {
    constructor(code, message) { super(message); this.code = code; }
  },
}));
jest.mock('../../src/main/reach/crypto', () => ({
  makeIdentity: () => ({ device: 'new' }), pairKey: () => new Uint8Array(),
  lock: (_key, from, to, note) => ({ from, to, note }), unlock: (_key, box) => box.note,
}));
jest.mock('../../src/main/reach/pairing', () => ({}));

test('binary chat pictures decode when a Hermes byte slice loses its Buffer methods', async () => {
  class HermesBytes extends Bytes {
    static get [Symbol.species]() { return Uint8Array; }
  }
  const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aDPsAAAAASUVORK5CYII=';
  const data = Bytes.from(png, 'base64');
  const header = { kind: 'acted', ok: true, n: 'picture-request',
    picture: { type: 'image/png', size: data.length, largeChunks: true } };
  const frame = new HermesBytes(Bytes.concat([Bytes.from(`\0${JSON.stringify(header)}\0`), data]));
  expect(frame.subarray(1, 2)).not.toBeInstanceOf(Bytes);
  const uri = readChatPicture(() => true, async () => readDeviceNote(frame).picture);
  await expect(uri).resolves.toBe(`data:image/png;base64,${png}`);
});

test.each(['reach-identity', 'reach-book'])('closing during the %s read prevents late initialization', async key => {
  const { Reach } = jest.requireActual('../device-core/reach');
  let release;
  let reached;
  const reading = new Promise(resolve => { reached = resolve; });
  const store = {
    read: async name => {
      if (name === key) {
        reached();
        return new Promise(resolve => { release = resolve; });
      }
      return name === 'reach-identity' ? { device: 'test' } : null;
    },
    write: jest.fn(),
  };
  const phone = new Reach({ kind: 'phone', store });
  const ready = phone.start();
  await reading;
  phone.stop();
  release(null);
  await ready;
  expect(store.write).not.toHaveBeenCalled();
  expect(mockLink).not.toHaveBeenCalled();
});

const task = {
  key: 'task', title: 'Review', agent: 'Codex', folder: '', line: '',
  state: 'waiting', mine: true, pending: [{ id: 'q', kind: 'question', question: 'Which one?', choices: ['A', 'B'] }],
};

function pairedPhone(options = {}, hostId = 'host') {
  const { Reach } = jest.requireActual('../device-core/reach');
  const phone = new Reach({ kind: 'phone', deviceSessions: false, ...options });
  const host = { device: hostId, name: 'Shared host', role: 'server' };
  const self = { device: 'phone', name: 'Phone', role: 'phone' };
  const book = { v: 1, members: [host, self], removed: [] };
  const find = device => book.members.find(member => member.device === device);
  phone.identity = self;
  phone.book = { trusted: find, get: find, list: () => book.members, for: () => book, wasRemoved: () => false };
  const link = Object.assign(new EventEmitter(), { state: 'member', welcome: { connection: 'on' }, stop: jest.fn() });
  phone.link = link;
  phone.standing = 'member';
  phone.online.add(host.device);
  phone.send = jest.fn(async () => {});
  phone.wire(link);
  const receive = note => phone.received({ from: host.device, to: self.device, note });
  return { phone, host: host.device, receive, link };
}

test('a phone runs no agents, so an action asked of it is refused at once', async () => {
  const { phone, host, receive } = pairedPhone();
  try {
    await receive({ kind: 'act', n: 'ask-1', at: Date.now(), act: { what: 'stop', task: 'task' } });
    await receive({ kind: 'act', n: '', at: Date.now(), act: { what: 'stop', task: 'task' } });
    await receive({ kind: 'act', n: 'x'.repeat(41), at: Date.now(), act: { what: 'stop', task: 'task' } });
    expect(phone.send.mock.calls).toEqual([
      [host, expect.objectContaining({ kind: 'acted', n: 'ask-1', ok: false, message: expect.stringContaining('runs no agents') })],
    ]);
  } finally {
    await phone.stop();
  }
});

test('an offline pairing signer is identified by its device name', async () => {
  const { phone } = pairedPhone();
  phone.book.issuers = () => [{ device: 'desktop', name: 'Office PC', role: 'computer' }];
  try {
    await expect(phone.openInvite()).rejects.toThrow('Open Togle on Office PC to add a device.');
  } finally {
    await phone.stop();
  }
});

test('the phone confirms only task reports that are current and usable as a change base', async () => {
  const { phone, host, receive, link } = pairedPhone();
  const delivery = { stream: 's'.repeat(16), sequence: 2 };
  const report = { kind: 'tasks', at: 2, tasks: [{ ...task, updatedAt: 1, commandsRunning: false }], delivery };
  const missing = { ...delivery, sequence: 3 };
  const accepted = jest.spyOn(phone, 'acceptTaskReport');
  try {
    await receive(report);
    await receive(report);
    link.emit('online', host, false);
    link.emit('online', host, true);
    await receive(report);
    await receive({ kind: 'task-changes', at: 4, base: 3, changed: [], order: 'recent', delivery: missing });
    const acks = phone.send.mock.calls.filter(([, note]) => note.kind === 'task-delivery-ack');
    expect(acks).toEqual([
      [host, { kind: 'task-delivery-ack', delivery, appliedAt: 2 }],
      [host, { kind: 'task-delivery-ack', delivery, appliedAt: 2 }],
      [host, { kind: 'task-delivery-ack', delivery }],
      [host, { kind: 'task-delivery-ack', delivery: missing }],
    ]);
    expect(accepted).toHaveBeenCalledTimes(1);
  } finally {
    await phone.stop();
  }
});

test('a phone keeps a background wait through a status update and clears it when active work resumes', async () => {
  const { phone, host, receive } = pairedPhone();
  const watching = { ...task, pending: [], state: 'working', updatedAt: 1, commandsRunning: false,
    waitingOn: { monitors: 1, shells: 1 } };
  const row = () => phone.remoteTasks().find(device => device.device === host).tasks[0];
  try {
    await receive({ kind: 'tasks', at: 1, tasks: [watching] });
    expect(row()).toMatchObject({ state: 'working', waitingOn: { monitors: 1, shells: 1 } });
    await receive({ kind: 'task-changes', base: 1, at: 2, changed: [], status: [{ key: task.key, updatedAt: 2 }] });
    expect(row()).toMatchObject({ updatedAt: 2, waitingOn: { monitors: 1, shells: 1 } });
    const { waitingOn, ...resumed } = watching;
    await receive({ kind: 'task-changes', base: 2, at: 3, changed: [{ ...resumed, updatedAt: 3 }] });
    expect(row()).toMatchObject({ updatedAt: 3, state: 'working' });
    expect(row()).not.toHaveProperty('waitingOn');
  } finally {
    await phone.stop();
  }
});

test('canceling while secure storage opens cannot start a delayed pairing attempt', async () => {
  let release;
  mockReach = {
    start: () => new Promise(resolve => { release = resolve; }), on: jest.fn(),
    cancelInvitation: jest.fn(), joinInvitation: jest.fn(),
  };
  const phone = createPhoneClient({ onChange: jest.fn() });
  const invitation = phone.joinInvitation('private test invitation');
  phone.cancelPair();
  release();
  await invitation;
  expect(mockReach.joinInvitation).not.toHaveBeenCalled();
  await phone.joinInvitation('another test invitation');
  expect(mockReach.joinInvitation).toHaveBeenCalledTimes(1);
});

test('reopening the same phone account waits for the previous queue write to finish', async () => {
  let release;
  const saving = new Promise(resolve => { release = resolve; });
  const clientOptions = { userId: 'queue-fixture', onChange: jest.fn() };
  mockReach = { start: async () => {}, stop: () => saving, on: jest.fn(), removeAllListeners: jest.fn() };
  const previous = createPhoneClient(clientOptions);
  await previous.ready;
  previous.close();

  const start = jest.fn(async () => {});
  mockReach = { start, stop: jest.fn(), on: jest.fn(), removeAllListeners: jest.fn() };
  const reopened = createPhoneClient(clientOptions);
  try {
    await Promise.resolve();
    expect(start).not.toHaveBeenCalled();
    release();
    await reopened.ready;
    expect(start).toHaveBeenCalledTimes(1);
  } finally {
    release();
    reopened.close();
  }
});

test('a phone keeps valid rows and exposes only bounded, unambiguous session and action fields', () => {
  const edit = { id: 'edit', kind: 'edit', files: ['private local path'] };
  const summaries = readTaskSummaries([
    { ...task, pending: [...task.pending, edit], extra: 'unused', canSend: true, canStop: true },
    { ...task, key: 'collision' }, { ...task, key: 'collision' },
    { ...task, key: 'invalid', title: {} },
    { ...task, key: 'older', pending: [{ ...task.pending[0], choices: ['A', null] }], updatedAt: 1e20, canSend: 'true' },
  ]);
  expect(summaries.map(row => row.key)).toEqual(['task', 'older']);
  expect(summaries[0].pending).toEqual([...task.pending, { id: 'edit', kind: 'edit' }]);
  expect(summaries[0]).not.toHaveProperty('extra');
  expect(summaries[1]).toMatchObject({ pending: [], updatedAt: 0 });
  expect(summaries[1]).not.toHaveProperty('canSend');
});

test('the phone keeps connector identity through task decoding and cannot act on incomplete or conflicting details', () => {
  const connector = 'mcp__example__listReports';
  const request = { id: 'call', kind: 'command', folder: '/demo', connector, approval: 'a'.repeat(43),
    command: connector + '\n{"view":"weekly"}' };
  const summary = data => readTaskSummaries([{ ...task, canSend: true, pending: [data] }])[0];
  const action = { what: 'allow-once', request: request.id, token: request.approval };
  const shown = summary({ ...request, extra: 'ignore' });
  expect(shown.pending).toEqual([request]);
  expect(canUsePhoneChat(shown, action)).toBe(true);
  expect(canUsePhoneChat(shown, { ...action, token: 'b'.repeat(43) })).toBe(false);
  for (const changed of [
    { command: connector + '\n{' }, { command: 'npm test' }, { connector: 'other' },
    { command: 'npm\u200b test', connector: undefined }, { folder: '/path\n/other' },
    { files: ['unexpected'] }, { kind: 'edit', files: ['file'], connector: undefined },
    { danger: 'x'.repeat(1001) },
  ]) {
    const data = { ...request, ...changed };
    const filtered = summary(data);
    expect(filtered.pending).toEqual([{ id: request.id, kind: data.kind }]);
    expect(canUsePhoneChat(filtered, action)).toBe(false);
    expect(canUsePhoneChat({ ...shown, pending: [data] }, action)).toBe(false);
  }
});

test('device capabilities follow the current relay and signed host snapshot, including legacy choice-only computers', async () => {
  let role = 'computer';
  let connection = 'on';
  let link = 'member';
  const device = () => ({ device: 'host', name: 'Computer', online: true, role });
  let report;
  let publish;
  const onChange = jest.fn();
  mockReach = {
    start: async () => {}, stop: jest.fn(), removeAllListeners: jest.fn(),
    on: (_event, listener) => { publish = listener; },
    state: () => ({ standing: 'member', link, connection, devices: [device()] }),
    remoteTasks: () => report ? [{ ...device(), ...report }] : [],
    replyOutbox: () => ({ queued: [], confirmations: [] }),
    act: jest.fn(async () => {}),
  };
  const phone = createPhoneClient({ onChange });
  await phone.ready;
  const snapshot = () => { publish(); return onChange.mock.lastCall[0]; };
  const answer = () => phone.answer('host', 'task', 'q', 0);
  expect(snapshot().devices[0]).toMatchObject({ tasksPending: true, canAct: false, tasks: [] });
  report = { tasks: [] };
  expect(snapshot().devices[0].tasksPending).toBeUndefined();
  report = { tasks: [task] };
  role = 'server';
  expect(snapshot().devices[0].canAct).toBe(false);
  await expect(answer()).rejects.toThrow();
  role = 'computer';
  report.canAct = false;
  await expect(answer()).rejects.toThrow();
  delete report.canAct;
  report.tasks = [{ ...task, agent: 'other' }];
  expect(snapshot().devices[0].canAct).toBe(false);
  await expect(answer()).rejects.toThrow();
  report.tasks = [task];
  expect(snapshot().devices[0].canAct).toBe(true);
  await answer();
  expect(mockReach.act).toHaveBeenCalledTimes(1);
  connection = 'needs-pro';
  expect(snapshot().devices).toEqual([]);
  connection = undefined;
  link = 'refused';
  expect(snapshot().devices).toEqual([]);
  phone.close();
});

test('a refreshed roster brings a paired host back and clears offline reports', async () => {
  const { Reach } = jest.requireActual('../device-core/reach');
  const phone = new Reach({ kind: 'phone' });
  const link = Object.assign(new EventEmitter(), { state: 'member', welcome: { connection: 'on' }, stop: jest.fn() });
  const self = { device: 'phone', name: 'Phone', role: 'phone' };
  const old = { device: 'old', name: 'Old host', role: 'computer' };
  const returned = { device: 'returned', name: 'Returning host', role: 'server' };
  const members = [self, old, returned];
  const find = id => members.find(member => member.device === id);
  phone.identity = self;
  phone.book = { list: () => members, get: find, trusted: find, issuers: () => [], manages: () => false };
  phone.link = link;
  phone.standing = 'member';
  phone.online.add(old.device);
  phone.acceptTaskReport({ ...old, tasks: [], phoneReports: true });
  phone.greet = jest.fn(async () => {});
  phone.send = jest.fn(async () => {});
  const changed = jest.fn();
  phone.on('changed', changed);
  phone.wire(link);

  const pending = phone.readPhoneReport(old.device, { kind: 'usage' }).catch(error => error);
  try {
    expect(phone.send).toHaveBeenCalledWith(old.device, expect.objectContaining({ kind: 'phone-read' }));
    const roster = [{ device: old.device, online: false }, { device: returned.device, online: true }, { device: 'unknown', online: true }];
    link.emit('presence', roster);
    expect(phone.state().devices.find(device => device.device === old.device)?.online).toBe(false);
    expect(phone.state().devices.find(device => device.device === returned.device)?.online).toBe(true);
    expect(phone.remoteTasks()).toEqual([]);
    await expect(pending).resolves.toMatchObject({ message: 'That report is unavailable.' });
    link.emit('presence', roster);
    expect(phone.greet.mock.calls).toEqual([[returned.device]]);
    expect(changed).toHaveBeenCalledTimes(1);
  } finally {
    phone.stop();
  }
});

test('a Cloudflare phone starts task sync when an online host becomes trusted', async () => {
  const { phone, host, receive, link } = pairedPhone();
  const arrived = { device: 'a'.repeat(22), name: 'New host', role: 'server' };
  const departed = { device: 'b'.repeat(22), name: 'Offline host', role: 'server' };
  const members = phone.book.list();
  Object.assign(phone.book, {
    wasRemoved: () => false, manages: () => false, issuers: () => [],
    merge: (incoming, _now, newlyTrusted) => {
      const added = incoming.members.filter(member => !phone.book.get(member.device));
      members.push(...added);
      newlyTrusted?.push(...added.map(member => member.device));
      return added.length > 0;
    },
  });
  phone.saveBook = jest.fn(async () => {});
  const update = { kind: 'book', book: { members: [arrived, departed] } };
  try {
    link.emit('online', departed.device, true);
    link.emit('presence', [{ device: host, online: true }, { device: arrived.device, online: true }]);
    expect(phone.send).not.toHaveBeenCalled();
    await receive(update);
    expect(phone.send.mock.calls.map(([device, note]) => [device, note.kind])).toEqual([
      [arrived.device, 'book'], [arrived.device, 'want'],
    ]);
    expect(phone.state().devices.find(device => device.device === departed.device)?.online).toBe(false);
    await phone.received({ from: arrived.device, to: phone.identity.device, note: { kind: 'tasks', at: 10, tasks: [task] } });
    expect(phone.remoteTasks()).toEqual([expect.objectContaining({ device: arrived.device, tasks: [expect.objectContaining({ key: task.key })] })]);
    await receive(update);
    expect(phone.send).toHaveBeenCalledTimes(2);
  } finally {
    phone.stop();
  }
});

test('the phone starts task sync before the greeting reply and repairs a missed task change', async () => {
  const { phone, host, receive } = pairedPhone();
  let releaseBook;
  phone.send.mockImplementation((_device, note) => note.kind === 'book'
    ? new Promise(resolve => { releaseBook = resolve; }) : Promise.resolve());
  try {
    const greeting = phone.greet(host);
    expect(phone.send.mock.calls.map(([, note]) => note.kind)).toEqual(['book', 'want']);
    expect(phone.send.mock.lastCall[1]).toMatchObject({ greeting: true, taskChanges: true, taskStatusChanges: true, taskRecentOrder: true });
    releaseBook();
    await greeting;

    const first = { ...task, pending: [], commandsRunning: false, updatedAt: 3 };
    const second = { ...first, key: 'second', updatedAt: 2 };
    await receive({ kind: 'tasks', at: 10, phoneReports: true, tasks: [first, second] });
    await receive({ kind: 'task-changes', base: 10, at: 11, changed: [], order: 'recent',
      status: [{ key: second.key, updatedAt: 4, line: 'New output' }] });
    expect(phone.remoteTasks()[0].tasks.map(row => row.key)).toEqual([second.key, first.key]);
    expect(phone.remoteTasks()[0].tasks[0].line).toBe('New output');
    await phone.refreshSessionSummaries();
    expect(phone.send.mock.lastCall[1]).toMatchObject({ kind: 'want', base: 11 });

    await receive({ kind: 'task-changes', base: 12, at: 13, changed: [] });
    expect(phone.remoteTasks()).toEqual([]);
    expect(phone.send.mock.lastCall[1]).toMatchObject({ kind: 'want' });
    expect(phone.send.mock.lastCall[1].base).toBeUndefined();
    expect(phone.send.mock.lastCall[1].greeting).toBeUndefined();
    await receive({ kind: 'task-changes', base: 11, at: 12, changed: [] });
    expect(phone.remoteTasks()).toEqual([]);
    await receive({ kind: 'tasks', at: 14, phoneReports: true, tasks: [second, first] });
    expect(phone.remoteTasks()[0]).toMatchObject({ at: 14, tasks: [second, first] });
  } finally {
    releaseBook?.();
    phone.stop();
  }
});

test('overlapping phone summary checks share a request for the same host revision', async () => {
  const { phone, host, receive } = pairedPhone();
  const requests = [];
  phone.send.mockImplementation((_device, note) => new Promise((resolve, reject) => {
    requests.push({ base: note.base, resolve, reject });
  }));
  const row = { ...task, pending: [], commandsRunning: false, updatedAt: 3 };
  try {
    await receive({ kind: 'tasks', at: 10, phoneReports: true, tasks: [row] });
    const first = phone.refreshSessionSummaries();
    const repeated = phone.refreshSessionSummaries();
    expect(requests.map(request => request.base)).toEqual([10]);
    requests[0].reject(new Error('The relay did not reply.'));
    await Promise.all([first, repeated]);

    const retry = phone.refreshSessionSummaries();
    await receive({ kind: 'task-changes', at: 11, base: 10, changed: [], status: [{ key: row.key, title: 'Updated task' }] });
    const current = phone.refreshSessionSummaries();
    expect(requests.map(request => request.base)).toEqual([10, 10, 11]);

    requests[1].resolve();
    await retry;
    const repeatedCurrent = phone.refreshSessionSummaries();
    expect(requests.map(request => request.base)).toEqual([10, 10, 11]);
    requests[2].resolve();
    await Promise.all([current, repeatedCurrent]);

    const later = phone.refreshSessionSummaries();
    expect(requests.map(request => request.base)).toEqual([10, 10, 11, 11]);
    requests[3].resolve();
    await later;
  } finally {
    phone.stop();
  }
});

test('scheduled phone refreshes skip recently updated hosts and resume checks every host', async () => {
  jest.useFakeTimers();
  const { phone, host, receive } = pairedPhone();
  const quiet = { device: 'quiet', name: 'Quiet host', role: 'server' };
  phone.book.list().push(quiet);
  phone.online.add(quiet.device);
  const row = { ...task, pending: [], commandsRunning: false, updatedAt: 3 };
  const requested = () => phone.send.mock.calls.map(([device]) => device);
  try {
    await receive({ kind: 'tasks', at: 10, tasks: [row] });
    await phone.received({ from: quiet.device, to: phone.identity.device, note: { kind: 'tasks', at: 20, tasks: [row] } });
    await jest.advanceTimersByTimeAsync(55_000);
    await receive({ kind: 'task-changes', base: 10, at: 11, changed: [], status: [{ key: row.key, line: 'New output' }] });
    await jest.advanceTimersByTimeAsync(5_000);

    await phone.refreshSessionSummaries(true);
    expect(requested()).toEqual([quiet.device]);
    expect(phone.send.mock.lastCall[1]).toMatchObject({ kind: 'want', base: 20 });
    phone.send.mockClear();
    await phone.refreshSessionSummaries();
    expect(requested()).toEqual([host, quiet.device]);

    await jest.advanceTimersByTimeAsync(9_999);
    await receive({ kind: 'tasks', at: 11, tasks: [{ ...row, line: 'New output' }] });
    await jest.advanceTimersByTimeAsync(1);
    phone.send.mockClear();
    await phone.refreshSessionSummaries(true);
    expect(requested()).toEqual([host, quiet.device]);
  } finally {
    phone.stop();
    jest.useRealTimers();
  }
});

test('a phone retries a missing first task list while relay acknowledgments are held', async () => {
  jest.useFakeTimers();
  const { phone, host, receive, link } = pairedPhone();
  delete phone.send;
  link.request = jest.fn(({ box }, timeout = 15_000) => box.note.kind === 'want'
    ? new Promise((_, reject) => setTimeout(() => reject(new Error('Relay acknowledgment timed out')), timeout)) : Promise.resolve({}));
  const wants = () => link.request.mock.calls.map(([{ box }]) => box.note).filter(note => note.kind === 'want');
  try {
    const greeting = phone.greet(host);
    expect(wants()).toHaveLength(1);
    expect(wants()[0].greeting).toBe(true);
    await jest.advanceTimersByTimeAsync(1_999);
    await phone.greet(host);
    expect(wants()).toHaveLength(1);
    await jest.advanceTimersByTimeAsync(1);
    expect(wants()).toHaveLength(2);
    expect(wants()[1].greeting).toBeUndefined();
    expect(wants()[1].resume).toBeUndefined();
    await jest.advanceTimersByTimeAsync(6_999);
    expect(wants()).toHaveLength(2);
    await jest.advanceTimersByTimeAsync(1);
    expect(wants()).toHaveLength(3);
    await greeting;
    await jest.advanceTimersByTimeAsync(11_999);
    expect(wants()).toHaveLength(3);
    await jest.advanceTimersByTimeAsync(1);
    expect(wants()).toHaveLength(4);

    await receive({ kind: 'tasks', at: 10, tasks: [task], phoneReports: true });
    expect(phone.remoteTasks()[0].tasks).toEqual([expect.objectContaining({ key: task.key })]);
    await jest.advanceTimersByTimeAsync(30_000);
    expect(wants()).toHaveLength(4);
  } finally {
    phone.stop();
    jest.useRealTimers();
  }
});

test('a phone resumes current task lists and applies authenticated changes after reconnecting', async () => {
  jest.useFakeTimers();
  const { phone, host, receive, link } = pairedPhone();
  const row = { ...task, pending: [], commandsRunning: false, updatedAt: 3, canSend: true };
  const report = { tasks: [row], phoneReports: true, canAct: true };
  const reconnect = () => {
    link.state = 'connecting';
    link.emit('state');
    link.state = 'member';
    link.emit('online', host, true);
    return phone.send.mock.lastCall[1].resume;
  };
  try {
    await receive({ kind: 'tasks', at: 10, ...report });
    const cached = phone.remoteTasks()[0].tasks;
    const resume = reconnect();
    expect(resume).toMatchObject({ base: 10, nonce: expect.any(String), snapshotToken: taskReportToken(report) });
    expect(phone.remoteTasks()).toEqual([]);
    await expect(phone.readPhoneReport(host, { kind: 'usage' })).rejects.toThrow('That report is unavailable.');

    const confirmation = { kind: 'tasks-current', at: 11, resume };
    await jest.advanceTimersByTimeAsync(2_000);
    expect(phone.send.mock.lastCall[1]).toMatchObject({ kind: 'want', greeting: true, resume });
    await receive(confirmation);
    expect(phone.remoteTasks()[0]).toMatchObject({ at: 11, canAct: true });
    expect(phone.remoteTasks()[0].tasks).toBe(cached);
    const sent = phone.send.mock.calls.length;
    await jest.advanceTimersByTimeAsync(2_000);
    expect(phone.send).toHaveBeenCalledTimes(sent);

    const next = reconnect();
    expect(next.base).toBe(11);
    expect(next.nonce).not.toBe(resume.nonce);
    expect(next.snapshotToken).toBe(resume.snapshotToken);
    const change = { kind: 'task-changes', at: 12, base: next.base, resume: { base: next.base, nonce: next.nonce },
      changed: [], status: [{ key: row.key, title: 'Updated while away' }] };
    await receive({ ...change, resume: { ...change.resume, nonce: resume.nonce } });
    expect(phone.remoteTasks()).toEqual([]);
    await jest.advanceTimersByTimeAsync(2_000);
    expect(phone.send.mock.lastCall[1]).toMatchObject({ kind: 'want', greeting: true, resume: next });
    await receive(change);
    expect(phone.remoteTasks()[0]).toMatchObject({ at: 12, tasks: [{ title: 'Updated while away' }] });

    const stalled = reconnect();
    expect(stalled.base).toBe(12);
    expect(stalled.snapshotToken).not.toBe(next.snapshotToken);
    await receive(change);
    expect(phone.remoteTasks()).toEqual([]);
    await jest.advanceTimersByTimeAsync(2_000);
    expect(phone.send.mock.lastCall[1]).toMatchObject({ kind: 'want', greeting: true, resume: stalled });
    await jest.advanceTimersByTimeAsync(2_000);
    expect(phone.send.mock.lastCall[1]).toMatchObject({ kind: 'want' });
    expect(phone.send.mock.lastCall[1].resume).toBeUndefined();
    await receive({ kind: 'tasks-current', at: 13, resume: stalled });
    expect(phone.remoteTasks()).toEqual([]);

    await receive({ kind: 'tasks', at: 13, tasks: [row], phoneReports: true, canAct: false });
    expect(phone.remoteTasks()[0]).toMatchObject({ at: 13, canAct: false });
  } finally {
    phone.stop();
    jest.useRealTimers();
  }
});

test('a phone follows compact Chat updates once and releases the feed when it closes', async () => {
  const { phone, host, receive } = pairedPhone();
  const first = { kind: 'agent', text: 'Already read' };
  const second = { kind: 'agent', text: 'Pushed from the host. '.repeat(330).trimEnd() };
  const history = { session: 's'.repeat(43), recorded: true, cursor: ['a'.repeat(43)] };
  const cached = { kind: 'session', task: task.key, activity: [first], usage: { readings: [], limits: [] }, history };
  const update = jest.fn();
  try {
    await receive({ kind: 'tasks', at: 10, tasks: [task], phoneReports: true, phoneChatChanges: true });
    expect(phone.followChat(host, task.key, cached, update)).toBeUndefined();
    await receive({ kind: 'tasks', at: 11, tasks: [task], phoneReports: true, phoneChatChanges: true, chatFollow: true });
    const close = phone.followChat(host, task.key, cached, update);
    const [, request] = phone.send.mock.lastCall;
    expect(request).toMatchObject({ kind: 'follow-chat', query: { task: task.key, longReplies: true, since: { entries: history.cursor } } });
    const pushed = { kind: 'chat-update', id: request.id, sequence: 1, report: { ...cached, activity: [second],
      history: { ...history, cursor: [0, 'b'.repeat(43)], delta: true } } };
    await receive(pushed);
    await receive(pushed);
    expect(update).toHaveBeenCalledTimes(1);
    expect(update.mock.lastCall[0].report.activity).toEqual([first, second]);
    expect(phone.send.mock.calls.filter(([, note]) => note.kind === 'chat-receipt')).toHaveLength(2);

    close();
    expect(phone.send.mock.lastCall.slice(0, 2)).toEqual([host, { kind: 'unfollow-chat', id: request.id }]);
    await receive({ ...pushed, sequence: 2 });
    expect(update).toHaveBeenCalledTimes(1);
    expect(phone.send.mock.calls.some(([, note]) => note.kind === 'phone-read')).toBe(false);
  } finally {
    await phone.stop();
  }
});

test('phone Chat refreshes with a short cursor and restores the unchanged rows', async () => {
  const { phone, host, receive } = pairedPhone();
  const query = { kind: 'session', task: task.key, view: 'chat' };
  const session = 's'.repeat(43);
  const cursor = ['a'.repeat(43), 'b'.repeat(43)];
  const token = createHash('sha256').update(JSON.stringify([session, true, cursor])).digest('base64url');
  const messages = [{ kind: 'you', text: 'Start here' }, { kind: 'agent', text: 'I started' }];
  const full = { kind: 'session', task: task.key, activity: messages, usage: { readings: [], limits: [] },
    history: { session, recorded: true, cursor, token } };
  try {
    await receive({ kind: 'tasks', at: 10, tasks: [task], phoneReports: true, phoneChatChanges: true });
    expect(phone.queuesPhoneReports(host)).toBe(true);
    const initial = phone.readPhoneReport(host, query);
    void initial.catch(() => undefined);
    let request = phone.send.mock.lastCall[1];
    expect(request.query).toEqual({ ...query, longReplies: true, pictures: true, since: null, cursorToken: true, livePreview: true });
    await receive({ kind: 'phone-report', n: request.n, report: full });
    const cached = await initial;

    const temporarilyEmpty = phone.readPhoneReport(host, query, cached);
    void temporarilyEmpty.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    const emptyQueue = { revision: 'z'.repeat(43), messages: [], canSend: true };
    await receive({ kind: 'phone-report', n: request.n, report: { ...full, activity: [], queue: emptyQueue,
      history: { session, recorded: false, cursor: [] } } });
    const retained = await temporarilyEmpty;
    expect(retained).toEqual({ ...full, queue: emptyQueue });

    const refresh = phone.readPhoneReport(host, query, retained);
    void refresh.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    expect(request.query).toEqual({ ...query, longReplies: true, pictures: true, since: null, cursorToken: token });
    const update = { kind: 'agent', text: 'I finished' };
    const nextCursor = [cursor[0], 'c'.repeat(43)];
    const queue = { revision: 'q'.repeat(43), messages: ['Follow up'], canSend: true };
    await receive({ kind: 'phone-report', n: request.n, report: { ...full, activity: [update], queue,
      history: { session, recorded: true, cursor: [0, nextCursor[1]], delta: true } } });
    const refreshed = await refresh;
    expect(refreshed.activity).toEqual([messages[0], update]);
    expect(refreshed.history.cursor).toEqual(nextCursor);
    expect(refreshed.queue).toEqual(queue);

    const unchangedQueue = phone.readPhoneReport(host, query, refreshed);
    void unchangedQueue.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    const queueToken = createHash('sha256').update(JSON.stringify([queue.revision, queue.messages, true, null])).digest('base64url');
    expect(request.query.queueToken).toBe(queueToken);
    await receive({ kind: 'phone-report', n: request.n, report: { ...full, activity: [], queue: 'unchanged',
      history: { session, recorded: true, cursor: [0, 1], delta: true } } });
    expect((await unchangedQueue).queue).toBe(refreshed.queue);

    const uncachedQueue = phone.readPhoneReport(host, query);
    void uncachedQueue.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    expect(request.query.queueToken).toBeUndefined();
    await receive({ kind: 'phone-report', n: request.n, report: { ...full, queue: 'unchanged' } });
    await expect(uncachedQueue).rejects.toThrow('That report is unavailable.');

    const queueRefresh = phone.readPhoneReport(host, query, refreshed);
    void queueRefresh.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    await receive({ kind: 'phone-report', n: request.n, report: { ...full, activity: [], queue: emptyQueue,
      history: { session, recorded: true, cursor: [0, 1], delta: true } } });
    const updatedQueue = await queueRefresh;
    expect(updatedQueue.activity).toBe(refreshed.activity);
    expect(updatedQueue.queue).toEqual(emptyQueue);

    const followingLive = phone.readPhoneReport(host, query, refreshed);
    void followingLive.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    const live = { ...full, activity: [{ kind: 'agent', text: 'Next steps' }],
      history: { session, recorded: false, cursor: ['d'.repeat(43)] } };
    live.history.token = createHash('sha256').update(JSON.stringify([session, false, live.history.cursor])).digest('base64url');
    await receive({ kind: 'phone-report', n: request.n, report: live });
    const lastLive = await followingLive;
    expect(lastLive).toEqual(live);

    const emptyLive = phone.readPhoneReport(host, query, lastLive);
    void emptyLive.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    await receive({ kind: 'phone-report', n: request.n, report: { ...live, model: 'Current model', activity: [], queue: emptyQueue,
      history: { session, recorded: false, cursor: [] } } });
    const keptLive = await emptyLive;
    expect(keptLive).toEqual({ ...live, model: 'Current model', queue: emptyQueue });

    const replaced = phone.readPhoneReport(host, query, keptLive);
    void replaced.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    expect(request.query.cursorToken).toBe(live.history.token);
    const nextSession = { ...full, activity: [], history: { session: 't'.repeat(43), recorded: false, cursor: [] } };
    await receive({ kind: 'phone-report', n: request.n, report: nextSession });
    await expect(replaced).resolves.toEqual(nextSession);

    await receive({ kind: 'tasks', at: 11, tasks: [task], phoneReports: true });
    expect(phone.queuesPhoneReports(host)).toBe(false);
    const legacy = phone.readPhoneReport(host, query, refreshed);
    void legacy.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    expect(request.query).toEqual({ ...query, longReplies: true, pictures: true });
    const { history: _unused, ...legacyReport } = full;
    await receive({ kind: 'phone-report', n: request.n, report: legacyReport });
    await expect(legacy).resolves.toEqual(legacyReport);
  } finally {
    phone.stop();
  }
});

test('a phone requests an earlier page without a live cursor and checks the reply boundary', async () => {
  const { phone, host, receive } = pairedPhone();
  const session = 's'.repeat(43);
  const older = { session, recorded: true, before: 'b'.repeat(43) };
  const query = { kind: 'session', task: task.key, view: 'chat', older };
  const recent = { kind: 'session', task: task.key, activity: [{ kind: 'agent', text: 'Recent message' }],
    usage: { readings: [], limits: [] }, history: { session, recorded: true, cursor: ['a'.repeat(43)] } };
  const page = { ...recent, activity: [{ kind: 'agent', text: 'Earlier message' }], history: older };
  try {
    await receive({ kind: 'tasks', at: 10, tasks: [task], phoneReports: true, phoneChatChanges: true });
    const requested = phone.readPhoneReport(host, query, recent);
    const request = phone.send.mock.lastCall[1];
    expect(request.query).toEqual({ ...query, longReplies: true, pictures: true });
    await receive({ kind: 'phone-report', n: request.n, report: page });
    await expect(requested).resolves.toEqual(page);

    const mismatched = phone.readPhoneReport(host, query, recent);
    const rejected = expect(mismatched).rejects.toThrow('That report is unavailable.');
    await receive({ kind: 'phone-report', n: phone.send.mock.lastCall[1].n,
      report: { ...page, history: { ...older, before: 'x'.repeat(43) } } });
    await rejected;
  } finally {
    await phone.stop();
  }
});

test('phone Chat reuses large usage reports only with the requested token and session', async () => {
  const { phone, host, receive } = pairedPhone();
  const query = { kind: 'session', task: task.key, view: 'chat' };
  const history = { session: 'h'.repeat(43), recorded: true, cursor: ['a'.repeat(43)] };
  const usage = { readings: ['Provider A · 1,000 tokens'], limits: Array.from({ length: 8 }, (_, index) => ({ label: `Quota ${index}`, usedPercent: 25 })) };
  const cached = { ...query, activity: [{ kind: 'agent', text: 'Ready' }], usage, history };
  const usageToken = 'u'.repeat(43);
  try {
    await receive({ kind: 'tasks', at: 10, tasks: [task], phoneReports: true, phoneChatChanges: true });
    const offer = phone.readPhoneReport(host, query, cached);
    void offer.catch(() => undefined);
    let request = phone.send.mock.lastCall[1];
    expect(request.query.usageToken).toBe(true);
    const full = { ...cached, usage: { ...usage, token: usageToken } };
    await receive({ kind: 'phone-report', n: request.n, report: full });
    const measured = await offer;

    const refresh = phone.readPhoneReport(host, query, measured);
    void refresh.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    expect(request.query.usageToken).toBe(usageToken);
    const compact = { ...cached, usage: { readings: [], limits: [], token: usageToken, unchanged: true } };
    await receive({ kind: 'phone-report', n: request.n, report: compact });
    expect((await refresh).usage).toBe(measured.usage);

    const replaced = phone.readPhoneReport(host, query, measured);
    void replaced.catch(() => undefined);
    request = phone.send.mock.lastCall[1];
    await receive({ kind: 'phone-report', n: request.n, report: { ...compact, history: { ...history, session: 'z'.repeat(43) } } });
    await expect(replaced).rejects.toThrow('That report is unavailable.');
  } finally {
    phone.stop();
  }
});

test.each(['sent', 'queued'])('a host receipt marks a phone message %s while the relay reply is held', async delivery => {
  const { phone, host, receive } = pairedPhone();
  let rejectRelay;
  phone.send.mockImplementationOnce(() => new Promise((_, reject) => { rejectRelay = reject; }));
  const confirmed = jest.fn();
  const failed = jest.fn();
  jest.useFakeTimers();
  const result = phone.act(host, { what: 'send-message', task: task.key, id: 'a'.repeat(24), text: 'Check the result' })
    .then(confirmed, failed);
  try {
    const { n } = phone.send.mock.lastCall[1];
    await receive({ kind: 'acted', n, ok: true, delivery });
    await jest.advanceTimersByTimeAsync(0);
    expect(confirmed).toHaveBeenCalledWith(delivery);
    expect(phone.asked.size).toBe(0);
  } finally {
    rejectRelay(new Error('The relay connection closed.'));
    await result;
    phone.stop();
    jest.useRealTimers();
  }
  expect(failed).not.toHaveBeenCalled();
});

test('a dropped host settles a pending phone action as unconfirmed right away', async () => {
  const { phone, host, link } = pairedPhone();
  const rejected = jest.fn();
  jest.useFakeTimers();
  try {
    void phone.act(host, { what: 'stop', task: task.key }).catch(rejected);
    link.emit('online', host, false);
    await jest.advanceTimersByTimeAsync(0);
    expect(rejected).toHaveBeenCalledWith(expect.objectContaining({ message: expect.stringContaining('before confirming the result') }));
    expect(phone.asked.size).toBe(0);
  } finally {
    phone.stop();
    jest.useRealTimers();
  }
});

test.each([
  { allowed: true, receipt: 'missing' },
  { allowed: true, receipt: 'matching' },
  { allowed: true, receipt: 'different' },
  { allowed: false, receipt: 'missing' },
])('a saved phone reply waits for a new host report after restart (Chat allowed $allowed, receipt $receipt)', async ({ allowed, receipt }) => {
  jest.useFakeTimers();
  const values = new Map();
  const store = {
    read: async key => values.get(key) ?? null,
    write: async (key, value) => { values.set(key, value); },
  };
  let now = 1_000;
  const hostId = 'h'.repeat(22);
  const options = { store, now: () => now, account: { who: () => ({ user: 'account' }) } };
  const first = pairedPhone(options, hostId);
  const restarted = pairedPhone(options, hostId);
  const message = { what: 'send-message', task: task.key, id: 'a'.repeat(24), text: 'Review the result' };
  const summary = (at, canSend) => ({ kind: 'tasks', at, phoneReports: true, canAct: true, tasks: [{ ...task, canSend }] });
  const attempts = () => restarted.phone.send.mock.calls.map(([, note]) => note).filter(note => note.kind === 'act');
  try {
    await first.phone.outbox.load();
    await first.receive(summary(1, true));
    first.link.emit('online', hostId, false);
    await first.phone.queueReply(hostId, message);
    expect(first.phone.queuedReplies()).toMatchObject([{ id: message.id, state: 'waiting' }]);
    expect(first.phone.send).not.toHaveBeenCalled();
    first.phone.stop();

    await restarted.phone.outbox.load();
    restarted.link.emit('online', hostId, true);
    await jest.advanceTimersByTimeAsync(0);
    expect(restarted.phone.queuedReplies()).toMatchObject([{ id: message.id, state: 'waiting' }]);
    expect(attempts()).toEqual([]);
    now = 2_000;
    await restarted.receive(summary(2, allowed));
    await jest.advanceTimersByTimeAsync(0);
    if (!allowed) {
      expect(attempts()).toEqual([]);
      expect(restarted.phone.queuedReplies()).toMatchObject([{ id: message.id, state: 'failed' }]);
      await restarted.phone.cancelQueuedReply(hostId, message.id);
    } else {
      expect(attempts()).toHaveLength(1);
      expect(attempts()[0].act).toMatchObject({ ...message, createdAt: now });
      restarted.link.emit('online', hostId, false);
      await jest.advanceTimersByTimeAsync(0);
      restarted.link.emit('online', hostId, true);
      now = 3_000;
      const greeting = restarted.phone.send.mock.calls.map(([, note]) => note).findLast(note => note.kind === 'want');
      expect(greeting.replyChecks).toEqual([{ id: message.id, digest: expect.stringMatching(/^[A-Za-z0-9_-]{43}$/) }]);
      const confirmation = { ...greeting.replyChecks[0], delivery: 'sent' };
      if (receipt === 'different') confirmation.digest = 'z'.repeat(43);
      await restarted.receive({ ...summary(3, true), ...(receipt === 'missing' ? {} : { replyReceipts: [confirmation] }) });
      await jest.advanceTimersByTimeAsync(0);
      if (receipt === 'matching') expect(attempts()).toHaveLength(1);
      else {
        expect(attempts()).toHaveLength(2);
        expect(attempts()[1].act).toEqual(attempts()[0].act);
        await restarted.receive({ kind: 'acted', n: attempts()[1].n, ok: true, delivery: 'sent' });
        await jest.advanceTimersByTimeAsync(0);
      }
    }
    expect(restarted.phone.queuedReplies()).toEqual([]);
  } finally {
    first.phone.stop();
    restarted.phone.stop();
    jest.useRealTimers();
  }
});

test.each(['offline before sending', 'disconnected after sending', 'no receipt', 'host refusal'])(
  'an Android Send handles %s without losing or duplicating the reply', async problem => {
    jest.useFakeTimers();
    const values = new Map();
    const store = { read: async name => values.get(name) ?? null, write: async (name, value) => { values.set(name, value); } };
    let now = 1_000;
    const { phone, host, receive, link } = pairedPhone({ store, now: () => now, account: { who: () => ({ user: 'account' }) } }, 'h'.repeat(22));
    phone.needsInvitation = () => false;
    phone.start = () => phone.outbox.load();
    mockReach = phone;
    const onChange = jest.fn();
    const client = createPhoneClient({ userId: 'send-fixture', onChange });
    const message = { what: 'send-message', id: 'c'.repeat(24), createdAt: now, text: 'Continue the review' };
    const summary = at => ({ kind: 'tasks', at, canAct: true, phoneReports: true, tasks: [{ ...task, canSend: true }] });
    const sends = () => phone.send.mock.calls.map(([, note]) => note).filter(note => note.kind === 'act');
    try {
      await client.ready;
      await receive(summary(1));
      if (problem === 'offline before sending') link.emit('online', host, false);
      const result = client.chat(host, task.key, message).then(value => ({ value }), error => ({ error }));
      await jest.advanceTimersByTimeAsync(0);
      if (problem !== 'offline before sending') expect(sends()).toHaveLength(1);

      now = 20_000;
      if (problem === 'host refusal') {
        await receive({ kind: 'acted', n: sends()[0].n, ok: false, message: 'The agent rejected the reply.' });
        expect((await result).error?.message).toBe('The agent rejected the reply.');
        expect(phone.queuedReplies()).toEqual([]);
        return;
      }
      if (problem === 'disconnected after sending') link.emit('online', host, false);
      if (problem === 'no receipt') await jest.advanceTimersByTimeAsync(15_000);
      expect(await result).toEqual({ value: 'waiting' });
      expect(phone.queuedReplies()).toMatchObject([{ id: message.id, state: 'waiting' }]);

      const previousSends = sends().length;
      if (problem === 'no receipt') await jest.advanceTimersByTimeAsync(5_000);
      else {
        link.emit('online', host, true);
        await jest.advanceTimersByTimeAsync(0);
        expect(sends()).toHaveLength(previousSends);
        await receive(summary(2));
      }
      await jest.advanceTimersByTimeAsync(0);
      expect(sends()).toHaveLength(previousSends + 1);
      expect(sends().at(-1).act).toMatchObject({ ...message, task: task.key });
      await receive({ kind: 'acted', n: sends().at(-1).n, ok: true, delivery: 'sent' });
      await jest.advanceTimersByTimeAsync(0);
      expect(phone.queuedReplies()).toEqual([]);
      expect(onChange.mock.lastCall[0].replyConfirmations).toMatchObject([{ id: message.id, device: host, delivery: 'sent' }]);
    } finally {
      client.close();
      jest.useRealTimers();
    }
  },
);

test('paired Linux hosts expose only their explicitly enabled live chat controls', async () => {
  const host = {
    device: 'vps', role: 'server', name: 'Linux VPS', online: true,
    phoneReports: true, canAct: true, tasks: [{ ...task, canSend: true }],
  };
  mockReach = {
    start: async () => {}, stop: jest.fn(), removeAllListeners: jest.fn(), on: jest.fn(),
    state: () => ({ standing: 'member', link: 'member', connection: 'on', devices: [host] }),
    remoteTasks: () => [host],
    replyOutbox: () => ({ queued: [], confirmations: [] }),
    canQueueReply: () => false,
    sendReply: jest.fn(async () => 'sent'),
    act: jest.fn(async () => undefined),
  };
  const phone = createPhoneClient({ onChange: jest.fn() });
  await phone.ready;
  await expect(phone.chat('vps', 'task', { what: 'stop' })).rejects.toThrow();
  const message = { what: 'send-message', text: 'Show the result', id: 'a'.repeat(24) };
  host.phoneReports = false;
  await expect(phone.chat('vps', 'task', message)).rejects.toThrow();
  host.phoneReports = true;
  await expect(phone.chat('vps', 'task', message)).resolves.toBe('sent');
  host.tasks[0].canStop = true;
  await phone.chat('vps', 'task', { what: 'stop' });
  expect(mockReach.sendReply.mock.calls).toEqual([['vps', { ...message, task: 'task' }]]);
  expect(mockReach.act.mock.calls).toEqual([['vps', { what: 'stop', task: 'task' }]]);
  phone.close();
});
