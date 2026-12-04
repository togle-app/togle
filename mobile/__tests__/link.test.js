import { EventEmitter } from 'node:events';
import NetInfo from '@react-native-community/netinfo';
import { AppState } from 'react-native';
import { CourierLink } from '../device-core/link';

jest.mock('@shared/courier-protocol', () => jest.requireActual('../../src/shared/courier-protocol'), { virtual: true });
jest.mock('../device-core/crypto', () => ({ signWith: () => 'signature' }));
jest.mock('@react-native-community/netinfo', () => ({ addEventListener: jest.fn() }));

class Socket extends EventEmitter {
  readyState = 1;
  sent = [];
  send(text) { this.sent.push(JSON.parse(text)); }
  close = jest.fn();
  receive(frame) { this.emit('message', JSON.stringify(frame), false); }
}

function fixture(options = {}, initialNetwork = { type: 'wifi', isConnected: true }) {
  const sockets = [];
  const unsubscribe = jest.fn();
  const appSubscription = { remove: jest.fn() };
  let appState, network;
  jest.spyOn(AppState, 'addEventListener').mockImplementation((_event, listener) => {
    appState = listener;
    return appSubscription;
  });
  NetInfo.addEventListener.mockImplementation(listener => {
    network = listener;
    listener(initialNetwork);
    return unsubscribe;
  });
  const link = new CourierLink({
    url: 'ws://relay.test/v1', identity: { device: 'test-phone' }, kind: 'phone',
    open: (_url, headers) => { const socket = new Socket(); socket.headers = headers; sockets.push(socket); return socket; },
    ...options,
  });
  link.start();
  return {
    link, sockets, unsubscribe, appSubscription,
    foreground: () => { appState?.('background'); appState?.('active'); },
    network: (type, isConnected = true, details) => network?.({ type, isConnected, details }),
  };
}

const welcome = (socket, settings = {}) => socket.receive({ t: 'welcome', member: true, connection: 'on', online: [], ...settings });

beforeEach(() => jest.useFakeTimers());
afterEach(() => { jest.restoreAllMocks(); jest.useRealTimers(); });

test('a Cloudflare connection includes admission on the upgrade and only the key proof in its frames', async () => {
  const socket = new Socket();
  const open = jest.fn(() => socket);
  const accountToken = jest.fn(async () => 'account-token');
  const { link } = fixture({ admission: async () => 'relay-admission', open, accountToken });
  await jest.advanceTimersByTimeAsync(0);
  expect(open).toHaveBeenCalledWith('ws://relay.test/v1?handshake=early', { Authorization: 'Bearer relay-admission' });
  socket.emit('open');
  socket.receive({ t: 'challenge', nonce: 'challenge' });
  await jest.advanceTimersByTimeAsync(0);
  expect(socket.sent).toEqual([{ t: 'prove', signature: 'signature' }]);
  expect(accountToken).not.toHaveBeenCalled();
  link.stop();
});

test('stopping cancels a pending Cloudflare admission without opening a late socket', async () => {
  let signal, grant;
  const open = jest.fn();
  const { link } = fixture({ admission: current => { signal = current; return new Promise(resolve => { grant = resolve; }); }, open });
  link.stop();
  expect(signal.aborted).toBe(true);
  grant('late-admission');
  await jest.advanceTimersByTimeAsync(0);
  expect(open).not.toHaveBeenCalled();
});

test('a stalled admission is aborted and a late ticket cannot replace its retry', async () => {
  jest.spyOn(Math, 'random').mockReturnValue(0.5);
  const attempts = [];
  const { link, sockets } = fixture({
    admission: signal => new Promise(resolve => attempts.push({ signal, resolve })),
  });
  try {
    await jest.advanceTimersByTimeAsync(14_999);
    expect(attempts).toHaveLength(1);
    expect(attempts[0].signal.aborted).toBe(false);
    await jest.advanceTimersByTimeAsync(1);
    expect(attempts[0].signal.aborted).toBe(true);

    // The original operation can stay pending even after its signal is aborted.
    await jest.advanceTimersByTimeAsync(1_000);
    expect(attempts).toHaveLength(2);
    attempts[0].resolve('late-admission');
    await jest.advanceTimersByTimeAsync(0);
    expect(sockets).toHaveLength(0);

    attempts[1].resolve('retry-admission');
    await jest.advanceTimersByTimeAsync(0);
    expect(sockets).toHaveLength(1);
    expect(sockets[0].headers.Authorization).toBe('Bearer retry-admission');
    welcome(sockets[0]);
    await jest.advanceTimersByTimeAsync(15_000);
    expect(attempts[1].signal.aborted).toBe(false);
    expect(link.state).toBe('member');
  } finally {
    link.stop();
  }
});

test('a phone opened offline reconnects as soon as a network returns before its first socket', async () => {
  const attempts = [];
  const { link, sockets, foreground, network, unsubscribe } = fixture({
    delays: [15_000],
    admission: signal => new Promise((resolve, reject) => attempts.push({ signal, resolve, reject })),
  }, { type: 'none', isConnected: false });
  try {
    attempts[0].reject(new Error('Offline'));
    await jest.advanceTimersByTimeAsync(0);
    expect(sockets).toHaveLength(0);

    network('wifi');
    expect(attempts).toHaveLength(2);
    foreground();
    network('wifi');
    expect(attempts).toHaveLength(2);
    expect(attempts[1].signal.aborted).toBe(false);

    network('cellular');
    expect(attempts[1].signal.aborted).toBe(true);
    expect(attempts).toHaveLength(3);
    attempts[1].resolve('stale-admission');
    await jest.advanceTimersByTimeAsync(0);
    expect(sockets).toHaveLength(0);
    attempts[2].resolve('current-admission');
    await jest.advanceTimersByTimeAsync(0);
    expect(sockets).toHaveLength(1);
    welcome(sockets[0]);
    expect(link.state).toBe('member');
  } finally {
    link.stop();
  }
  expect(unsubscribe).toHaveBeenCalledTimes(1);
});

test('network details and an IP change preserve a responsive socket and its pending requests', async () => {
  const admission = jest.fn(async () => 'relay-admission');
  const { link, sockets, network } = fixture({ admission }, { type: 'wifi', isConnected: true, details: { ipAddress: null } });
  try {
    await jest.advanceTimersByTimeAsync(0);
    const [first] = sockets;
    welcome(first);

    network('wifi', true, { ipAddress: '192.0.2.10' });
    network('wifi', true, { ipAddress: null });
    network('unknown');
    network('wifi', true, { ipAddress: '192.0.2.10' });
    await jest.advanceTimersByTimeAsync(0);
    expect(admission).toHaveBeenCalledTimes(1);
    expect(first.close).not.toHaveBeenCalled();
    expect(first.sent).toEqual([]);

    const request = link.request({ t: 'devices', device: 'a'.repeat(22) });
    void request.catch(() => undefined);
    const lookup = first.sent.at(-1);
    network('wifi', true, { ipAddress: null });
    network('wifi', true, { ipAddress: '192.0.2.11' });
    expect(first.close).not.toHaveBeenCalled();
    const roster = first.sent.at(-1);
    expect(roster.t).toBe('devices');
    expect(roster.id).not.toBe(lookup.id);
    await jest.advanceTimersByTimeAsync(1_999);
    first.receive({ t: 'ok', id: roster.id, devices: [] });
    first.receive({ t: 'ok', id: lookup.id, devices: [] });
    await expect(request).resolves.toMatchObject({ id: lookup.id });
    await jest.advanceTimersByTimeAsync(1);
    expect(first.close).not.toHaveBeenCalled();
    expect(admission).toHaveBeenCalledTimes(1);
    expect(link.state).toBe('member');
  } finally {
    link.stop();
  }
});

test('a network change gives a silent phone socket a short deadline without duplicating an active check', async () => {
  jest.spyOn(Math, 'random').mockReturnValue(0.5);
  const admission = jest.fn(async () => 'relay-admission');
  const { link, sockets, foreground, network } = fixture({ admission });
  try {
    await jest.advanceTimersByTimeAsync(0);
    const [socket] = sockets;
    welcome(socket);
    foreground();
    await jest.advanceTimersByTimeAsync(100);
    network('cellular');
    expect(socket.close).not.toHaveBeenCalled();
    await jest.advanceTimersByTimeAsync(1_000);
    network('wifi');
    expect(socket.sent.map(frame => frame.t)).toEqual(['devices']);
    await jest.advanceTimersByTimeAsync(999);
    expect(socket.close).not.toHaveBeenCalled();
    await jest.advanceTimersByTimeAsync(1);
    expect(socket.close).toHaveBeenCalledTimes(1);
    await jest.advanceTimersByTimeAsync(250);
    expect(sockets).toHaveLength(2);
    expect(admission).toHaveBeenCalledTimes(2);
  } finally {
    link.stop();
  }
});

test.each([false, true])('a silent socket is replaced by the liveness deadline (automatic keepalive %s)', async autoPong => {
  const { link, sockets } = fixture({ delays: [10], liveness: { every: 200, timeout: 100 },
    ...(autoPong ? { admission: async () => 'relay-admission' } : {}) });
  await jest.advanceTimersByTimeAsync(0);
  const [first] = sockets;
  welcome(first, { autoPong });
  const action = link.request({ t: 'send' });
  const failed = expect(action).rejects.toThrow('connection closed');
  await jest.advanceTimersByTimeAsync(200);
  expect(first.sent.at(-1).t).toBe(autoPong ? 'ping' : 'devices');
  await jest.advanceTimersByTimeAsync(99);
  expect(first.sent.at(-1).t).toBe('devices');
  expect(first.close).not.toHaveBeenCalled();
  await jest.advanceTimersByTimeAsync(20);
  await failed;
  expect(first.close).toHaveBeenCalledTimes(1);
  expect(sockets).toHaveLength(2);
  expect(link.state).toBe('connecting');
  link.stop();
});

test('Cloudflare keepalives alternate with roster checks and a resume requests the full roster', async () => {
  const { link, sockets, foreground } = fixture({ admission: async () => 'relay-admission', liveness: { every: 200, timeout: 100 } });
  const presence = jest.fn();
  link.on('presence', presence);
  try {
    await jest.advanceTimersByTimeAsync(0);
    const [socket] = sockets;
    welcome(socket, { autoPong: true });
    await jest.advanceTimersByTimeAsync(200);
    expect(socket.sent).toEqual([{ t: 'ping', id: 'keepalive' }]);
    socket.receive({ t: 'ok', id: 'keepalive' });
    await jest.advanceTimersByTimeAsync(0);
    expect(presence).not.toHaveBeenCalled();

    await jest.advanceTimersByTimeAsync(200);
    const roster = [{ device: 'a'.repeat(22), online: true }];
    expect(socket.sent.at(-1).t).toBe('devices');
    socket.receive({ t: 'ok', id: socket.sent.at(-1).id, devices: roster });
    await jest.advanceTimersByTimeAsync(0);
    expect(presence).toHaveBeenCalledWith(roster);

    await jest.advanceTimersByTimeAsync(200);
    expect(socket.sent.at(-1).t).toBe('ping');
    foreground();
    socket.receive({ t: 'ok', id: 'keepalive' });
    await jest.advanceTimersByTimeAsync(0);
    expect(socket.sent.map(frame => frame.t)).toEqual(['ping', 'devices', 'ping', 'devices']);
    expect(socket.close).not.toHaveBeenCalled();
  } finally {
    link.stop();
  }
});

test('a missing Cloudflare keepalive falls back to a roster check within the same deadline', async () => {
  const { link, sockets } = fixture({ admission: async () => 'relay-admission', liveness: { every: 200, timeout: 100 } });
  try {
    await jest.advanceTimersByTimeAsync(0);
    const [socket] = sockets;
    welcome(socket, { autoPong: true });
    await jest.advanceTimersByTimeAsync(200);
    expect(socket.sent.at(-1).t).toBe('ping');
    await jest.advanceTimersByTimeAsync(49);
    expect(socket.sent).toHaveLength(1);
    await jest.advanceTimersByTimeAsync(1);
    const fallback = socket.sent.at(-1);
    expect(fallback.t).toBe('devices');
    socket.receive({ t: 'ok', id: 'keepalive' });
    socket.receive({ t: 'ok', id: fallback.id, devices: [] });
    await jest.advanceTimersByTimeAsync(200);
    expect(socket.sent.map(frame => frame.t)).toEqual(['ping', 'devices', 'devices']);
    expect(socket.close).not.toHaveBeenCalled();
  } finally {
    link.stop();
  }
});

test('foreground checks immediately, and a usable network change bypasses backoff', async () => {
  const { link, sockets, foreground, network, unsubscribe, appSubscription } = fixture({ delays: [15_000] });
  const [first] = sockets;
  welcome(first);
  foreground();
  const probe = first.sent.at(-1);
  expect(probe.t).toBe('devices');
  first.receive({ t: 'error', id: probe.id, code: 'later', message: 'Service busy' });
  await jest.advanceTimersByTimeAsync(0);
  expect(first.close).not.toHaveBeenCalled();
  network('wifi'); // No change.
  expect(sockets).toHaveLength(1);
  first.emit('close');
  network('none', false);
  expect(sockets).toHaveLength(1);
  network('cellular');
  expect(sockets).toHaveLength(2);
  network('wifi');
  expect(sockets).toHaveLength(3);
  expect(sockets[1].close).toHaveBeenCalledTimes(1);
  link.stop();
  expect(unsubscribe).toHaveBeenCalledTimes(1);
  expect(appSubscription.remove).toHaveBeenCalledTimes(1);
  await jest.advanceTimersByTimeAsync(30_000);
  expect(sockets).toHaveLength(3);
});

test.each([
  { pending: undefined, label: 'a fresh roster request' },
  { pending: 'devices', label: 'a pending roster request' },
  { pending: 'ping', label: 'a pending keepalive' },
])('resuming gives $label five seconds to prove the socket is alive', async ({ pending }) => {
  const { link, sockets, foreground } = fixture({
    admission: async () => 'relay-admission', delays: [10], liveness: { every: 200, timeout: 10_000 },
  });
  try {
    await jest.advanceTimersByTimeAsync(0);
    const [socket] = sockets;
    welcome(socket, { autoPong: pending === 'ping' });
    if (pending) await jest.advanceTimersByTimeAsync(300);

    foreground();
    expect(socket.sent.map(frame => frame.t)).toEqual([pending ?? 'devices']);
    await jest.advanceTimersByTimeAsync(2_000);
    foreground();
    await jest.advanceTimersByTimeAsync(2_999);
    expect(socket.close).not.toHaveBeenCalled();
    await jest.advanceTimersByTimeAsync(1);
    expect(socket.close).toHaveBeenCalledTimes(1);

    await jest.advanceTimersByTimeAsync(20);
    expect(sockets).toHaveLength(2);
    expect(link.state).toBe('connecting');
  } finally {
    link.stop();
  }
});

test.each([false, true])('session traffic keeps the phone connected during a missing wake roster (probe pending %s)', async pending => {
  const { link, sockets, foreground } = fixture({
    admission: async () => 'relay-admission', delays: [10], liveness: { every: 200, timeout: 10_000 },
  });
  try {
    await jest.advanceTimersByTimeAsync(0);
    const [socket] = sockets;
    welcome(socket, { autoPong: !pending });
    if (pending) await jest.advanceTimersByTimeAsync(200);

    foreground();
    expect(socket.sent.map(frame => frame.t)).toEqual(['devices']);
    await jest.advanceTimersByTimeAsync(4_999);
    socket.receive({ t: 'box', box: { from: 'a'.repeat(22), to: 'test-phone', nonce: 'fixture', box: 'sealed' }, at: 1 });
    await jest.advanceTimersByTimeAsync(1);
    expect(socket.close).not.toHaveBeenCalled();
    expect(link.state).toBe('member');
    if (pending) await jest.advanceTimersByTimeAsync(5_000);

    await jest.advanceTimersByTimeAsync(200);
    expect(socket.sent.map(frame => frame.t)).toEqual(['devices', 'devices']);
    await jest.advanceTimersByTimeAsync(10_000);
    expect(socket.close).toHaveBeenCalledTimes(1);
    expect(link.state).toBe('connecting');
  } finally {
    link.stop();
  }
});

test('foreground refreshes the roster and keeps a live update newer than a delayed roster reply', async () => {
  const { link, sockets, foreground } = fixture();
  const [socket] = sockets;
  const device = 'a'.repeat(22);
  const roster = [{ device, online: true }];
  const presence = jest.fn();
  link.on('presence', presence);
  welcome(socket);
  try {
    foreground();
    const first = socket.sent.at(-1);
    socket.receive({ t: 'online', device, online: true });
    socket.receive({ t: 'ok', id: first.id, devices: [{ device, online: false }] });
    await jest.advanceTimersByTimeAsync(0);
    expect(presence).not.toHaveBeenCalled();

    foreground();
    socket.receive({ t: 'ok', id: socket.sent.at(-1).id, devices: [null] });
    await jest.advanceTimersByTimeAsync(0);
    expect(presence).not.toHaveBeenCalled();

    foreground();
    socket.receive({ t: 'ok', id: socket.sent.at(-1).id, devices: roster });
    await jest.advanceTimersByTimeAsync(0);
    expect(presence).toHaveBeenCalledTimes(1);
    expect(presence).toHaveBeenCalledWith(roster);
    expect(socket.close).not.toHaveBeenCalled();
  } finally {
    link.stop();
  }
});

test('continued failures retry within 15 seconds even at the top of the jitter range', async () => {
  jest.spyOn(Math, 'random').mockReturnValue(0.999);
  const { link, sockets } = fixture();
  for (let attempt = 1; attempt <= 8; attempt++) {
    sockets.at(-1).emit('close');
    await jest.advanceTimersByTimeAsync(15_000);
    expect(sockets).toHaveLength(attempt + 1);
  }
  link.stop();
});

test('a dropped Cloudflare session starts reconnecting after a quarter second', async () => {
  jest.spyOn(Math, 'random').mockReturnValue(0.5);
  const { link, sockets } = fixture({ admission: async () => 'fixture-admission' });
  try {
    await jest.advanceTimersByTimeAsync(0);
    welcome(sockets[0]);
    sockets[0].emit('close');
    await jest.advanceTimersByTimeAsync(249);
    expect(sockets).toHaveLength(1);
    await jest.advanceTimersByTimeAsync(1);
    expect(sockets).toHaveLength(2);
  } finally {
    link.stop();
  }
});

test('a quick reconnect reuses an accepted admission and requests a fresh one if rejected', async () => {
  const admission = jest.fn()
    .mockImplementationOnce(async () => ({ token: 'first-admission', reconnectUntil: Date.now() + 30_000, canReuse: () => true }))
    .mockResolvedValue('fresh-admission');
  const { link, sockets, network } = fixture({ admission });
  try {
    await jest.advanceTimersByTimeAsync(0);
    welcome(sockets[0]);
    sockets[0].emit('close');
    network('cellular');
    await jest.advanceTimersByTimeAsync(0);
    expect(admission).toHaveBeenCalledTimes(1);
    expect(sockets[1].headers.Authorization).toBe('Bearer first-admission');

    sockets[1].emit('close');
    await jest.advanceTimersByTimeAsync(0);
    expect(admission).toHaveBeenCalledTimes(2);
    expect(sockets[2].headers.Authorization).toBe('Bearer fresh-admission');
  } finally {
    link.stop();
  }
});

test.each(['never opens', 'opens just before the deadline'])('a stalled Cloudflare handshake is replaced when the socket %s', async stage => {
  const admission = jest.fn(async () => 'relay-admission');
  const { link, sockets } = fixture({ admission, delays: [10] });
  try {
    await jest.advanceTimersByTimeAsync(14_999);
    const [first] = sockets;
    if (stage === 'opens just before the deadline') first.emit('open');
    expect(first.close).not.toHaveBeenCalled();

    await jest.advanceTimersByTimeAsync(1);
    expect(first.close).toHaveBeenCalledTimes(1);
    // Native WebSocket may leave the close callback pending. The next attempt can still start.
    await jest.advanceTimersByTimeAsync(12);
    expect(admission).toHaveBeenCalledTimes(2);
    expect(sockets).toHaveLength(2);

    welcome(first);
    expect(link.state).toBe('connecting');
    welcome(sockets[1]);
    expect(link.state).toBe('member');
    await jest.advanceTimersByTimeAsync(15_000);
    expect(sockets[1].close).not.toHaveBeenCalled();
  } finally {
    link.stop();
  }
});

test.each([
  { label: 'the previous socket never received a welcome', accepted: false, elapsed: 0, current: true },
  { label: 'the reconnect window ended', accepted: true, elapsed: 30_000, current: true },
  { label: 'the current device credentials changed', accepted: true, elapsed: 0, current: false },
])('a reconnect requests a new admission when $label', async ({ accepted, elapsed, current }) => {
  const admission = jest.fn(async () => ({ token: 'admission', reconnectUntil: Date.now() + 30_000, canReuse: () => current }));
  const { link, sockets, network } = fixture({ admission, liveness: { every: 60_000, timeout: 10_000 } });
  try {
    await jest.advanceTimersByTimeAsync(0);
    if (accepted) welcome(sockets[0]);
    await jest.advanceTimersByTimeAsync(elapsed);
    if (accepted) sockets[0].emit('close');
    network('cellular');
    await jest.advanceTimersByTimeAsync(0);
    expect(admission).toHaveBeenCalledTimes(2);
    expect(sockets).toHaveLength(2);
  } finally {
    link.stop();
  }
});

test('an open socket also has a deadline to receive its welcome', async () => {
  const { link, sockets, foreground, network } = fixture({ delays: [15_000], accountToken: async () => 'test-token' });
  const [first] = sockets;
  first.emit('open');
  expect(first.sent.at(-1).t).toBe('hello');
  await jest.advanceTimersByTimeAsync(19_999);
  expect(first.close).not.toHaveBeenCalled();
  await jest.advanceTimersByTimeAsync(1);
  expect(first.close).toHaveBeenCalledTimes(1);
  foreground();
  expect(sockets).toHaveLength(2);
  sockets[1].receive({ t: 'refused', code: 'account', message: 'Sign in again' });
  sockets[1].emit('close');
  foreground();
  network('cellular');
  await jest.advanceTimersByTimeAsync(30_000);
  expect(link.state).toBe('refused');
  expect(sockets).toHaveLength(2);
  link.stop();
});
