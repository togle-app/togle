import { EventEmitter } from 'node:events';
import { createPhoneClient } from '../device-core/native-client.mjs';
import { readTaskSummaries } from '../device-core/task-summaries';

let mockReach;
const mockLink = jest.fn();
jest.mock('../device-core/reach', () => ({
  Reach: class {
    constructor() { return mockReach; }
  },
}));
jest.mock('../device-core/link', () => ({ CourierLink: (...args) => mockLink(...args) }));
jest.mock('../device-core/crypto', () => ({ makeIdentity: () => ({ device: 'new' }) }));
jest.mock('../device-core/pairing', () => ({}));

test.each(['reach-identity', 'reach-acted'])('closing during the %s read prevents late initialization', async key => {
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

test('canceling a signed-in phone stops its guest connection and promptly releases the pending code request', async () => {
  jest.useFakeTimers();
  try {
    const { Reach } = jest.requireActual('../device-core/reach');
    const phone = new Reach({ kind: 'phone', account: { who: () => ({ email: 'phone@example.test' }) } });
    const link = { state: 'connecting', start: jest.fn(), stop: jest.fn(), request: jest.fn() };
    phone.link = link;
    const previous = phone.showCode();
    phone.cancelCode();
    expect(link.stop).toHaveBeenCalledTimes(1);
    const next = phone.showCode();
    await jest.advanceTimersByTimeAsync(60);
    await previous;
    expect(link.request).not.toHaveBeenCalled();
    phone.cancelCode();
    await jest.advanceTimersByTimeAsync(60);
    await next;
    expect(link.start).toHaveBeenCalledTimes(2);
    expect(jest.getTimerCount()).toBe(0);
  } finally {
    jest.useRealTimers();
  }
});

test('canceling while secure storage opens cannot start a delayed pairing attempt', async () => {
  let release;
  mockReach = {
    start: () => new Promise(resolve => { release = resolve; }), on: jest.fn(),
    showCode: jest.fn(), cancelCode: jest.fn(), joinInvitation: jest.fn(),
  };
  const phone = createPhoneClient({ onChange: jest.fn() });
  const code = phone.pair();
  phone.cancelPair();
  const invitation = phone.joinInvitation('private test invitation');
  phone.cancelPair();
  release();
  await Promise.all([code, invitation]);
  expect(mockReach.showCode).not.toHaveBeenCalled();
  expect(mockReach.joinInvitation).not.toHaveBeenCalled();
  await phone.pair();
  expect(mockReach.showCode).toHaveBeenCalledTimes(1);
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
  phone.book = { list: () => members, get: find, trusted: find };
  phone.link = link;
  phone.standing = 'member';
  phone.online.add(old.device);
  phone.remote.set(old.device, { ...old, tasks: [], phoneReports: true });
  phone.greet = jest.fn(async () => {});
  phone.send = jest.fn(async () => {});
  const changed = jest.fn();
  phone.on('changed', changed);
  phone.wire(link);

  const pending = phone.readPhoneReport(old.device, { kind: 'usage' }).catch(error => error);
  try {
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

test('paired Linux hosts expose only their explicitly enabled live chat controls', async () => {
  const host = {
    device: 'vps', role: 'server', name: 'Linux VPS', online: true,
    phoneReports: true, canAct: true, tasks: [{ ...task, canSend: true }],
  };
  mockReach = {
    start: async () => {}, stop: jest.fn(), removeAllListeners: jest.fn(), on: jest.fn(),
    state: () => ({ standing: 'member', link: 'member', connection: 'on', devices: [host] }),
    remoteTasks: () => [host],
    act: jest.fn(async (_device, action) => action.what === 'send-message' ? 'sent' : undefined),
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
  expect(mockReach.act.mock.calls).toEqual([
    ['vps', { ...message, task: 'task' }],
    ['vps', { what: 'stop', task: 'task' }],
  ]);
  phone.close();
});
