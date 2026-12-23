import React from 'react';
import { Linking, Text, TextInput } from 'react-native';
import Renderer from 'react-test-renderer';
import { Agents } from '../src/Agents';
import { usageSummary } from '../../src/shared/usage-display';
import { agentIconName, agentName } from '../src/icons';
import { config } from '../src/config.generated';
import type { Device, Task } from '../src/device-client';
import type { PhoneReport } from '../src/phone-report';
import type { LoadReport } from '../src/ReportUsage';

const task = (key: string, folder: string, state: Task['state']): Task => ({
  key,
  title: 'Task ' + key,
  agent: 'Codex',
  folder,
  state,
  line: '',
  mine: true,
  pending: [],
});
const device = (tasks: Task[]): Device => ({
  device: 'host',
  name: 'Work laptop',
  role: 'computer',
  online: true,
  canAct: true,
  tasks,
});

async function show(devices: Device[], loadReport: LoadReport = jest.fn(), loadMoreSessions?: (device: string) => Promise<void>) {
  let tree!: Renderer.ReactTestRenderer;
  const page = (hosts: Device[]) => (
    <Agents devices={hosts} active loadReport={loadReport} loadMoreSessions={loadMoreSessions} onOpen={jest.fn()} />
  );
  await Renderer.act(async () => {
    tree = Renderer.create(page(devices));
  });
  const words = () =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  const press = (label: string) =>
    Renderer.act(async () => {
      const targets = tree.root.findAll(
        node => typeof node.props.onPress === 'function',
      );
      const target =
        targets.find(node => node.props.accessibilityLabel === label) ??
        targets.find(node =>
          node
            .findAllByType(Text)
            .some(child => child.props.children === label),
        );
      expect(target).toBeDefined();
      await target?.props.onPress();
    });
  const update = (hosts: Device[]) =>
    Renderer.act(async () => { tree.update(page(hosts)); });
  return { tree, words, press, update };
}

test('a computer with one folder lists its sessions without a folder line, and a row names its folder', async () => {
  const { tree, words } = await show([
    device([task('a', 'website', 'working'), task('b', 'website', 'idle')]),
  ]);
  expect(words()).toContain('2 sessions · 1 device online');
  expect(words()).toContain('Codex · website');
  expect(words()).not.toContain('website');
  await Renderer.act(() => tree.unmount());
});

test('a computer with several folders keeps a fold for each', async () => {
  const { tree, words } = await show([
    device([task('a', 'website', 'working'), task('b', 'docs', 'idle')]),
  ]);
  expect(words()).toEqual(expect.arrayContaining(['website', 'docs']));
  expect(words()).toContain('Task b');
  const fold = tree.root
    .findAll(node => typeof node.props.onPress === 'function')
    .find(node =>
      node.findAllByType(Text).some(child => child.props.children === 'docs'),
    );
  await Renderer.act(async () => fold?.props.onPress());
  expect(words()).not.toContain('Task b');
  expect(words()).toContain('Task a');
  await Renderer.act(() => tree.unmount());
});

test('an empty computer describes whether shared sessions are available', async () => {
  const host = device([]);
  const { tree, words, update } = await show([host]);
  try {
    expect(words()).toContain('This computer hasn’t shared any sessions yet.');
    await update([{ ...host, phoneReports: true }]);
    expect(words()).toContain('No recent sessions shared.');
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test('earlier sessions are loaded on demand and remain in the same device list', async () => {
  const current = task('current', 'website', 'working');
  const earlier = task('earlier', 'docs', 'idle');
  const host = { ...device([current]), phoneReports: true, moreSessions: true as const };
  const load = jest.fn().mockResolvedValue(undefined);
  const { tree, words, update, press } = await show([host], jest.fn(), load);
  try {
    expect(words()).toContain('Show earlier sessions');
    expect(load).not.toHaveBeenCalled();
    await press('Show earlier sessions');
    expect(load).toHaveBeenCalledWith(host.device);
    await update([{ ...host, tasks: [current, earlier], moreSessions: undefined }]);
    expect(words()).toEqual(expect.arrayContaining(['Task current', 'Task earlier']));
    expect(words()).not.toContain('Show earlier sessions');
  } finally { await Renderer.act(() => tree.unmount()); }
});

test('a filter can load matching earlier sessions even when none are visible yet', async () => {
  const current = task('current', 'app', 'idle');
  const earlier = task('earlier', 'app', 'waiting');
  const host = { ...device([current]), phoneReports: true, moreSessions: true as const };
  const load = jest.fn().mockRejectedValueOnce(new Error('offline')).mockResolvedValueOnce(undefined);
  const { tree, words, update, press } = await show([host], jest.fn(), load);
  try {
    await press('Waiting 0');
    expect(words()).not.toContain('Task current');
    expect(words()).not.toContain('No agents waiting');
    expect(words()).toContain('1+ sessions · 1 device online');
    expect(words()).toContain('Show earlier sessions');
    await press('Show earlier sessions');
    expect(words()).toContain('Couldn’t load earlier sessions. Try again.');
    await press('Show earlier sessions');
    expect(load).toHaveBeenCalledTimes(2);
    await update([{ ...host, tasks: [current, earlier], moreSessions: undefined }]);
    expect(words()).toContain('Task earlier');
    expect(words()).not.toContain('Task current');
    expect(words()).not.toContain('Couldn’t load earlier sessions. Try again.');
  } finally { await Renderer.act(() => tree.unmount()); }
});

test('a session row shows its host update time and changes in place on a new snapshot', async () => {
  const at = Date.UTC(2026, 10, 28, 12, 34);
  const showDate = (time: number) => 'Updated ' + new Intl.DateTimeFormat(undefined, {
    year: 'numeric', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit',
  }).format(time);
  const first = { ...task('a', 'website', 'working'), updatedAt: at };
  const second = { ...task('b', 'website', 'idle'), updatedAt: 0 };
  const { tree, words, update } = await show([device([first, second])]);
  expect(words().filter(word => typeof word === 'string' && word.startsWith('Updated ')))
    .toEqual([showDate(at)]);
  await update([device([{ ...first, updatedAt: at + 60_000 }, second])]);
  expect(words()).toContain(showDate(at + 60_000));
  expect(words()).not.toContain(showDate(at));
  await Renderer.act(() => tree.unmount());
});

test('a filter with nothing in it says so and leads back to all agents', async () => {
  const { tree, words, press } = await show([
    device([task('a', 'website', 'working')]),
  ]);
  await press('Waiting 0');
  expect(words()).toContain('No agents waiting');
  expect(words()).not.toContain('Task a');
  await press('Show all agents');
  expect(words()).toContain('Task a');
  expect(words()).not.toContain('No agents waiting');
  await Renderer.act(() => tree.unmount());
});

test('the Waiting filter shows sessions that need the user and the Working filter shows active turns', async () => {
  const host = device([
    { ...task('background', 'website', 'working'), waitingOn: { monitors: 1, shells: 1 } },
    task('active', 'website', 'working'),
    task('approval', 'website', 'waiting'),
  ]);
  const { tree, words, press } = await show([host]);
  try {
    expect(words()).toContain('Background · 1 monitor and 1 shell');
    expect(words()).toContain('Waiting for you');
    await press('Waiting 1');
    expect(words()).toContain('Task approval');
    expect(words()).not.toContain('Task background');
    expect(words()).not.toContain('Task active');
    await press('Working 1');
    expect(words()).toContain('Task active');
    expect(words()).not.toContain('Task background');
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test('Recent shows only sessions updated in the last 24 hours', async () => {
  const now = Date.now();
  const recent = { ...task('recent', 'website', 'idle'), updatedAt: now - 60_000 };
  const old = { ...task('old-working', 'website', 'working'), updatedAt: now - 25 * 3600_000 };
  const host = { ...device([recent, old, task('no-date', 'website', 'idle')]), moreSessions: true as const };
  const load = jest.fn().mockResolvedValue(undefined);
  const { tree, words, press, update } = await show([host], jest.fn(), load);
  try {
    expect(words()).toContain('Show earlier sessions');
    await press('Recent 1');
    expect(words()).toContain('Task recent');
    expect(words()).not.toContain('Task old-working');
    expect(words()).not.toContain('Task no-date');
    expect(words()).not.toContain('Show earlier sessions');
    await update([{ ...host, tasks: [old] }]);
    expect(words()).not.toContain(host.name);
    expect(words()).toContain('No sessions updated in the last day.');
    expect(load).not.toHaveBeenCalled();
    await update([host]);
    await press('Working 1');
    expect(words()).toContain('Task old-working');
    expect(words()).not.toContain('Task recent');
    await press('All agents');
    await press('Show earlier sessions');
    expect(load).toHaveBeenCalledWith(host.device);
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test('offline snapshots stay readable but never count as live work or an actionable question', async () => {
  const host = device([
    { ...task('cached', 'website', 'working'), updatedAt: Date.now() - 1000 },
    task('question', 'website', 'waiting'),
  ]);
  const other = { ...device([task('active', 'elsewhere', 'working')]), name: 'Server', device: 'server' };
  const { tree, words, press, update } = await show([host, other]);
  try {
    await press('Working 2');
    await update([{ ...host, online: false }, other]);
    expect(words()).toContain('Task active');
    expect(words()).not.toContain('Task cached');
    await press('Waiting 0');
    expect(words()).not.toContain('Task question');
    await press('Recent 1');
    expect(words()).toContain('Task cached');
    expect(words()).toContain('Offline');
    await press('Working 1');
    await update([host, other]);
    expect(words()).toContain('Task cached');
    await press('Waiting 1');
    expect(words()).toContain('Task question');
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test('going offline leaves the device visible even with a session filter selected', async () => {
  const host = device([task('a', 'website', 'working')]);
  const { tree, words, press, update } = await show([host]);
  await press('Working 1');
  await update([{ ...host, online: false, tasks: [] }]);
  expect(words()).toContain('1 paired device');
  expect(words()).toContain('Work laptop');
  expect(words()).toContain(
    'Shared sessions appear when this device is online.',
  );
  expect(words()).not.toContain('No agents working');
  await update([host]);
  expect(
    tree.root.findAll(node => node.props.accessibilityLabel === 'Working 1')[0]
      .props.accessibilityState.selected,
  ).toBe(true);
  await Renderer.act(() => tree.unmount());
});

test.each([
  ['dev', 'Dev sync guide', 'https://github.com/togle-app/togle/blob/build/docs/development.md#daily-controls'],
  ['production', 'Latest Linux release', 'https://github.com/togle-app/togle/releases/latest'],
])('%s servers never send a user to Beta during an upgrade', async (channel, label, url) => {
  const setting = jest.replaceProperty(config, 'channel', channel);
  const open = jest.spyOn(Linking, 'openURL').mockResolvedValue(undefined);
  const server: Device = { ...device([]), device: 'server', name: 'Older server',
    role: 'server', online: false, canAct: false, updateRequired: true };
  const { tree, words, press } = await show([server]);
  try {
    expect(words().flat()).toContain(label);
    expect(words().flat().join(' ')).not.toMatch(/beta/i);
    await press(label);
    expect(open).toHaveBeenCalledWith(url);
  } finally {
    open.mockRestore();
    setting.restore();
    await Renderer.act(() => tree.unmount());
  }
});

test('an older host keeps its upgrade notice visible in a filtered list', async () => {
  const laptop = device([task('a', 'website', 'working')]);
  const server: Device = { ...device([]), device: 'server', name: 'Older server', role: 'server',
    online: false, canAct: false, updateRequired: true };
  const { tree, words, press, update } = await show([laptop, server]);
  await press('Working 1');
  expect(words()).toContain('Older server');
  expect(words().flat()).toContain('Update required');
  expect(words()).toContain('Install the latest Togle Beta on this server to reconnect.');
  const open = jest.spyOn(Linking, 'openURL').mockResolvedValue(undefined);
  try {
    await press('Linux beta releases');
    expect(open).toHaveBeenCalledWith('https://github.com/togle-app/togle/releases');
  } finally {
    open.mockRestore();
  }
  await update([laptop, { ...server, updateRequired: undefined, online: true }]);
  expect(words().flat()).not.toContain('Update required');
  expect(words()).not.toContain('Linux beta releases');
  await Renderer.act(() => tree.unmount());
});

test('a profile keeps its own name and the CLI icon on every usage row', () => {
  expect(agentIconName('Account 2', 'codex-p-01234567890123456789')).toBe('codex');
  expect(agentIconName('Codex · Account 2')).toBe('Codex');
  expect(agentIconName('codex-account2')).toBe('codex');
  expect(agentIconName('Personal', 'codex-account2')).toBe('codex');
  expect(agentIconName('Claude Code · Team')).toBe('Claude Code');
  expect(agentIconName('Codex Tools')).toBe('Codex Tools');
  expect(agentName('Codex · Account 2')).toBe('Codex · Account 2');
});

test('usage summaries expose the exact readings, separate costs and limit details on demand', async () => {
  const tokens = '2,107,312,406 tokens · Last 7 days';
  const sources = ['Anthropic API · ≈ $96.90', 'ChatGPT subscription · 373,310,049 tokens'];
  expect(usageSummary(['1,234 tokens'])).toBe('1,234 tokens');
  expect(usageSummary(['552,659,529 tokens · Last 7 days'])).toBe('553M tokens · Last 7 days');
  const load = jest.fn().mockResolvedValue({ kind: 'usage', agents: [
    { runner: 'codex', name: 'Codex', usage: { readings: [tokens], limits: [] } },
    { runner: 'hermes', name: 'Hermes', usage: { readings: sources, limits: [{ label: 'ChatGPT weekly', usedPercent: 42 }] } },
  ] });
  const { tree, press, words } = await show([{ ...device([]), phoneReports: true, agentUsage: true }], load);
  try {
    await press('Agent usage');
    expect(words()).toEqual(expect.arrayContaining(['2.11B tokens · Last 7 days', '2 readings', '42%', 'Weekly']));
    expect(words()).not.toContain(tokens);
    expect(words()).not.toContain(sources[0]);
    await press('Codex usage on Work laptop');
    await press('Hermes account limits on Work laptop');
    expect(words()).toEqual(expect.arrayContaining([tokens, ...sources]));
    await press('Hermes account limits on Work laptop');
    expect(words()).not.toContain(sources[1]);
    expect(words()).toContain(tokens);
  } finally { await Renderer.act(() => tree.unmount()); }
});

test('a profile with only its weekly limit shows what is left and the local reset time on tap', async () => {
  const resetsAt = Date.now() + 36 * 3600000;
  const load = jest.fn().mockResolvedValue({ kind: 'usage', agents: [{
    runner: 'codex-p-01234567890123456789', name: 'Codex · Account 2',
    usage: { readings: [], limits: [{ label: 'weekly', usedPercent: 77, resetsAt }] },
  }] });
  const {tree, press, words} = await show([{ ...device([]), phoneReports: true, agentUsage: true }], load);
  try {
    await press('Agent usage');
    expect(words()).toEqual(expect.arrayContaining(['Limit used', 'Weekly', '77%']));
    expect(words()).not.toContain('Not reported');
    const details = '23% left · Resets ' + new Intl.DateTimeFormat(undefined, {
      month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit',
    }).format(resetsAt);
    expect(words()).not.toContain(details);
    await press('Codex · Account 2 account limits on Work laptop');
    expect(words()).toContain(details);
  } finally { await Renderer.act(() => tree.unmount()); }
});

test('usage distinguishes a failed read from a successful report and can be retried', async () => {
  const host = {
    ...device([task('a', 'website', 'working')]),
    phoneReports: true,
  };
  const load = jest
    .fn()
    .mockRejectedValueOnce(new Error('timed out'))
    .mockResolvedValue({
      kind: 'usage',
      agents: [
        {
          runner: 'codex',
          name: 'Codex',
          usage: { readings: ['123 tokens'], limits: [] },
        },
      ],
    });
  const { tree, words, press } = await show([host], load);
  await press('Agent usage');
  expect(words()).toContain('Couldn’t read usage from this device.');
  expect(words()).not.toContain('Not reported');
  await press('Retry usage on Work laptop');
  expect(words()).toContain('123 tokens');
  expect(words()).not.toContain('Couldn’t read usage from this device.');
  await Renderer.act(() => tree.unmount());
});

test('a host can show installed agent usage without sessions, and withdrawing access clears it', async () => {
  const host = { ...device([]), phoneReports: true, agentUsage: false };
  const load = jest.fn().mockResolvedValue({
    kind: 'usage',
    agents: [{
      runner: 'codex',
      name: 'Codex',
      usage: { readings: ['123 tokens'], limits: [{ label: 'Weekly', usedPercent: 17 }] },
    }],
  });
  const { tree, words, press, update } = await show([host], load);
  try {
    await press('Agent usage');
    expect(words()).toContain('Agent usage is private on this device.');
    expect(load).not.toHaveBeenCalled();
    await update([{ ...host, agentUsage: true }]);
    expect(words()).toContain('123 tokens');
    await press('Codex account limits on Work laptop');
    expect(words().flat(Infinity)).toContain('Weekly');
    await update([host]);
    expect(words()).not.toContain('123 tokens');
    expect(words().flat(Infinity)).not.toContain('Weekly');
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test('a delayed usage report stays hidden when the host withdraws access during a read', async () => {
  const host = { ...device([]), phoneReports: true, agentUsage: true };
  let answer!: () => void;
  const load = jest.fn(() => new Promise<PhoneReport>(resolve => {
    answer = () => resolve({
      kind: 'usage',
      agents: [{ runner: 'codex', name: 'Codex', usage: { readings: ['123 tokens'], limits: [] } }],
    });
  }));
  const { tree, words, press, update } = await show([host], load);
  try {
    await press('Agent usage');
    expect(load).toHaveBeenCalledTimes(1);
    await update([{ ...host, agentUsage: false }]);
    await Renderer.act(async () => answer());
    expect(words()).toContain('Agent usage is private on this device.');
    expect(words()).not.toContain('123 tokens');
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test('a pause previews a conversation and a canceled touch leaves it unread', async () => {
  jest.useFakeTimers();
  const onPeek = jest.fn();
  const onOpen = jest.fn();
  const host = device([task('a', 'website', 'working')]);
  let tree!: Renderer.ReactTestRenderer;
  try {
    await Renderer.act(async () => {
      tree = Renderer.create(
        <Agents devices={[host]} active loadReport={jest.fn()} onPeek={onPeek} onOpen={onOpen} />,
      );
    });
    const row = tree.root.findAll(
      node =>
        typeof node.props.onPressIn === 'function' &&
        node.findAllByType(Text).some(child => child.props.children === 'Task a'),
    )[0];
    expect(row).toBeDefined();

    await Renderer.act(async () => row.props.onPressIn());
    await Renderer.act(async () => jest.advanceTimersByTime(120));
    expect(onPeek).not.toHaveBeenCalled();
    await Renderer.act(async () => row.props.onPressOut());
    await Renderer.act(async () => jest.advanceTimersByTime(180));
    expect(onPeek).not.toHaveBeenCalled();

    await Renderer.act(async () => row.props.onPressIn());
    await Renderer.act(async () => jest.advanceTimersByTime(180));
    expect(onPeek).toHaveBeenCalledWith(host, host.tasks[0]);
    expect(onOpen).not.toHaveBeenCalled();

    await Renderer.act(async () => { row.props.onPressIn(); row.props.onPress(); });
    expect(onOpen).toHaveBeenCalledWith(host, host.tasks[0]);
    await Renderer.act(async () => jest.advanceTimersByTime(180));
    expect(onPeek).toHaveBeenCalledTimes(1);
  } finally {
    await Renderer.act(() => tree?.unmount());
    jest.useRealTimers();
  }
});

test('priority groups work across devices and search keeps each session on its original computer', async () => {
  const first = device([task('working', 'Website', 'working')]);
  const second = {...device([task('approve', 'Billing', 'waiting')]), name: 'Mac mini', device: 'mac'};
  const open = jest.fn();
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<Agents active devices={[first, second]} loadReport={jest.fn()} onOpen={open} />);
  });
  const texts = () => tree.root.findAllByType(Text).map(row => row.props.children);
  const press = (label: string) => Renderer.act(async () => {
    const node = tree.root.findAll(n => n.props.accessibilityLabel === label && typeof n.props.onPress === 'function')[0];
    node.props.onPress();
  });
  try {
    await press('By priority');
    expect(texts().indexOf('Task approve')).toBeLessThan(texts().indexOf('Task working'));
    expect(texts()).toContain('Codex · Mac mini · Billing');
    const search = tree.root.findByType(TextInput);
    await Renderer.act(async () => { search.props.onChangeText('bill'); });
    expect(texts()).not.toContain('Task working');
    const result = tree.root.findAll(n => typeof n.props.onPress === 'function' && n.props.accessibilityHint === 'Opens the conversation on Mac mini')[0];
    await Renderer.act(async () => result.props.onPress());
    expect(open).toHaveBeenCalledWith(second, second.tasks[0]);
    await press('Clear search');
    await press('By device');
    expect(texts()).toContain('Task working');
  } finally { await Renderer.act(() => tree.unmount()); }
});
