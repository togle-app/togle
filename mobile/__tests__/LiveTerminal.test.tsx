import React from 'react';
import { ScrollView, StyleSheet, Text } from 'react-native';
import Renderer from 'react-test-renderer';
import type { TerminalSize } from '../../src/shared/remote-terminal';
import type { TerminalViewer } from '../device-core/terminal-watch';
import type { Device, Task } from '../src/device-client';

const mockViews: Record<'write' | 'show', jest.Mock>[] = [];
jest.mock('expo', () => ({
  requireOptionalNativeModule: () => null,
  requireNativeView: () => {
    const { forwardRef, useImperativeHandle, useState } = require('react');
    const { View } = require('react-native');
    return forwardRef(function TogleTerminal(props: object, ref: unknown) {
      const [handle] = useState(() => {
        const made = {
          write: jest.fn().mockResolvedValue(undefined),
          show: jest.fn().mockResolvedValue(undefined),
        };
        mockViews.push(made);
        return made;
      });
      useImperativeHandle(ref, () => handle);
      return <View {...props} testID="terminal" />;
    });
  },
}));
jest.mock('react-native-safe-area-context', () => {
  const { createContext } = require('react');
  return { SafeAreaInsetsContext: createContext(null) };
});

const { LiveTerminal } =
  require('../src/LiveTerminal') as typeof import('../src/LiveTerminal');

const host = {
  device: 'studio',
  name: 'Studio PC',
  role: 'computer',
  online: true,
} as Device;
const task: Task = {
  key: 'one',
  title: 'Review',
  agent: 'claude',
  state: 'working',
  folder: 'website',
  line: '',
  mine: true,
  remoteTerminal: true,
  pending: [],
};
const command = {
  id: 'r1',
  kind: 'command',
  folder: 'C:\\work\\website',
  command: 'npm run migrate',
  approval: 'a'.repeat(43),
} as const;
const waiting: Task = { ...task, state: 'waiting', pending: [command] };

let tree: Renderer.ReactTestRenderer | undefined;
let viewer: TerminalViewer;
const stop = jest.fn();
const onClose = jest.fn();
const onDecide = jest.fn();
const watch = jest.fn((_size: TerminalSize, given: TerminalViewer) => {
  viewer = given;
  return stop;
});
beforeEach(() => {
  jest.useFakeTimers();
  mockViews.length = 0;
});
afterEach(async () => {
  await Renderer.act(() => tree?.unmount());
  tree = undefined;
  jest.useRealTimers();
  jest.clearAllMocks();
});

const page = (
  props: Partial<React.ComponentProps<typeof LiveTerminal>> = {},
) => (
  <LiveTerminal
    host={host}
    task={task}
    agent="claude"
    watch={watch}
    onDecide={onDecide}
    onClose={onClose}
    {...props}
  />
);
const change = (
  props: Partial<React.ComponentProps<typeof LiveTerminal>>,
) => Renderer.act(async () => tree!.update(page(props)));
const view = () =>
  tree!.root.findAll(
    node => node.props.testID === 'terminal' && typeof node.type === 'string',
  )[0].props;
function expectFits() {
  const screen = tree!.root.findAll(
    node => node.props.testID === 'terminal' && typeof node.type === 'string',
  )[0];
  expect(StyleSheet.flatten(screen.props.style)).toMatchObject({ flex: 1 });
  for (let node = screen.parent; node; node = node.parent) {
    expect(node.type === ScrollView && node.props.horizontal).toBe(false);
  }
}

const tapTerminal = () => Renderer.act(async () => view().onRequestInput());
/** The native view says that it is laid out. Without rows of its own it takes the 40 that fit. */
const layOut = () =>
  Renderer.act(async () =>
    view().onGrid({
      nativeEvent: { cols: view().cols, rows: view().rows ?? 40 },
    }),
  );
async function open(
  props?: Partial<React.ComponentProps<typeof LiveTerminal>>,
) {
  await Renderer.act(async () => {
    tree = Renderer.create(page(props));
  });
  await layOut();
}
const draw = async (part: Parameters<TerminalViewer['draw']>[0]) => {
  let done = false;
  await Renderer.act(async () => {
    viewer.draw(part).then(() => {
      done = true;
    });
  });
  return () => done;
};
const shown = () => mockViews[mockViews.length - 1];
const words = () =>
  tree!.root
    .findAllByType(Text)
    .map(node => [node.props.children].flat().join(''));
const buttons = (label: string) =>
  tree!.root.findAll(
    node =>
      typeof node.props.onPress === 'function' &&
      [node.props.accessibilityLabel, node.props.title].includes(label),
  );
const press = (label: string) =>
  Renderer.act(async () => buttons(label)[0].props.onPress());
const pinch = (step: number) =>
  Renderer.act(async () => view().onTextSize({ nativeEvent: { step } }));
const pass = (ms: number) =>
  Renderer.act(async () => jest.advanceTimersByTime(ms));

test('a closed terminal opens in the size that fits this phone, and keeps its view', async () => {
  await open();
  const fits = { cols: view().cols, rows: 40 };
  expect(fits.cols).toBeGreaterThanOrEqual(52);
  expect(watch).toHaveBeenCalledTimes(1);
  expect(watch.mock.calls[0][0]).toEqual(fits);

  await draw({ data: 'cGFja2Vk', compressed: true, reset: true, size: fits });
  await draw({ data: 'more' });
  expect(mockViews).toHaveLength(1);
  expect(shown().show.mock.calls).toEqual([['cGFja2Vk', true]]);
  expect(shown().write.mock.calls).toEqual([['more']]);
  expect(view()).toMatchObject({ ...fits, typing: false });
  expectFits();
  expect(words()).toEqual(
    expect.arrayContaining([
      'Claude Code · website',
      'Working · Studio PC',
    ]),
  );
  expect(watch).toHaveBeenCalledTimes(1);
});

test('the entire desktop grid fits the phone even after a pinch or a remote resize', async () => {
  await open();
  const size = { cols: 120, rows: 32 };
  const drawn = await draw({ data: 'wide', reset: true, size });
  // Nothing is written before the view has the terminal's own grid.
  expect(drawn()).toBe(false);
  expect(view()).toMatchObject(size);
  expect(shown().show).not.toHaveBeenCalled();

  await layOut();
  expect(drawn()).toBe(true);
  expect(shown().show.mock.calls).toEqual([['wide', false]]);
  expect(watch).toHaveBeenCalledTimes(1);

  expectFits();
  await pinch(-1);
  await pinch(1);
  expectFits();
  expect(view()).toMatchObject(size);
  expect(mockViews).toHaveLength(2);

  // Someone makes the window there smaller.
  await draw({ data: 'narrow', reset: true, size: { cols: 90, rows: 25 } });
  await layOut();
  expect(view()).toMatchObject({ cols: 90, rows: 25 });
  expect(shown().show.mock.calls).toEqual([['narrow', false]]);
  expectFits();
});

test('a narrow terminal never needs a horizontal swipe', async () => {
  await open();
  await draw({ data: 'x', reset: true, size: { cols: 40, rows: 20 } });
  await layOut();
  expectFits();
  await pinch(1);
  expectFits();
  expect(view().cols).toBe(40);
});

test('a tap requests the keyboard only while the live pane has a writer', async () => {
  await open();
  const write = jest.fn();
  await Renderer.act(async () => viewer.input?.(write));
  await tapTerminal();
  expect(view().typing).toBe(false);
  await draw({ data: 'ready', reset: true, size: { cols: view().cols, rows: 40 } });
  expect(buttons('Type in the terminal')).toHaveLength(0);
  const key = () => view().onInput({ nativeEvent: { text: 'x', data: '' } });
  key();
  await tapTerminal();
  expect(write).not.toHaveBeenCalled();
  expect(view().typing).toBe(true);
  key();
  expect(write.mock.calls).toEqual([['x']]);

  await press('Control');
  await Renderer.act(async () => viewer.input?.());
  expect(view().typing).toBe(false);
  expect(view().modifiers).toEqual([]);
  key();
  await Renderer.act(async () => viewer.input?.(write));
  expect(view().typing).toBe(false);
  await tapTerminal();
  expect(view().typing).toBe(true);
  await Renderer.act(async () => viewer.waiting());
  expect(view().typing).toBe(false);
  expect(write).toHaveBeenCalledTimes(1);
});

test('a wheel press scrolls without typing, and Chat keeps the same screen without accepting input', async () => {
  await open();
  const write = jest.fn();
  await Renderer.act(async () => viewer.input?.(write));
  const size = { cols: view().cols, rows: 40 };
  await draw({ data: '\x1b[?1049h\x1b[?1003h\x1b[?1006h', reset: true, size });
  const wheel = (up = true) => view().onInput({ nativeEvent: {
    wheel: true, data: '', text: up ? '\x1b[<64;23;12M' : '\x1b[<65;23;12M',
  } });
  wheel();
  expect(view().typing).toBe(false);
  expect(write.mock.calls).toEqual([['\x1b[<64;23;12M']]);
  await tapTerminal();
  expect(view().typing).toBe(true);
  await change({ visible: false });
  expect(view().typing).toBe(false);
  wheel();
  view().onInput({ nativeEvent: { text: 'x', data: '' } });
  await draw({ data: 'new output while in Chat' });
  await change({ visible: true });
  expect(view().typing).toBe(false);
  expect(mockViews).toHaveLength(1);
  expect(watch).toHaveBeenCalledTimes(1);
  expect(stop).not.toHaveBeenCalled();
  expect(shown().show).toHaveBeenCalledTimes(1);
  expect(shown().write).toHaveBeenCalledWith('new output while in Chat');
  wheel(false);
  await Renderer.act(async () => viewer.input?.());
  wheel();
  expect(write.mock.calls).toEqual([['\x1b[<64;23;12M'], ['\x1b[<65;23;12M']]);
});

test('a tap on a view-only terminal does not open the keyboard', async () => {
  await open();
  await draw({ data: 'x', reset: true, size: { cols: view().cols, rows: 40 } });
  expect(buttons('Type in the terminal')).toHaveLength(0);
  expect(buttons('New terminal')).toHaveLength(0);
  await tapTerminal();
  expect(view().typing).toBe(false);
  expect(() =>
    view().onInput({ nativeEvent: { text: 'x', data: '' } }),
  ).not.toThrow();
});

test('a lost connection leaves the screen and says so, and a closed terminal can be asked for again', async () => {
  await open();
  await pass(699);
  expect(words()).not.toContain('Opening the terminal on Studio PC…');
  await pass(1);
  expect(words()).toContain('Opening the terminal on Studio PC…');
  await draw({ data: 'x', reset: true, size: { cols: view().cols, rows: 40 } });
  expect(words()).not.toContain('Opening the terminal on Studio PC…');

  await Renderer.act(async () => viewer.waiting());
  await pass(700);
  expect(words()).toContain('Reconnecting to Studio PC…');
  expect(mockViews).toHaveLength(1);
  await draw({ data: 'y', reset: true, size: { cols: view().cols, rows: 40 } });
  expect(words()).not.toContain('Reconnecting to Studio PC…');

  await Renderer.act(async () =>
    viewer.ended('This terminal is closed on the computer.'),
  );
  expect(words()).toContain('This terminal is closed on the computer.');
  await press('Try again');
  expect(stop).toHaveBeenCalledTimes(1);
  expect(watch).toHaveBeenCalledTimes(2);
  expect(words()).not.toContain('This terminal is closed on the computer.');

  await press('Close the terminal');
  expect(onClose).toHaveBeenCalledTimes(1);
  await Renderer.act(() => tree!.unmount());
  expect(stop).toHaveBeenCalledTimes(2);
});

test('a phone whose connection is gone says that the terminal is closed', async () => {
  await open({ watch: () => undefined });
  expect(words()).toContain('This terminal is closed.');
});

test('a new approval puts away the keyboard without typing an answer or leaving Terminal', async () => {
  await open();
  const write = jest.fn();
  await Renderer.act(async () => viewer.input?.(write));
  await draw({ data: 'ready', reset: true, size: { cols: view().cols, rows: 40 } });
  await tapTerminal();
  expect(view().typing).toBe(true);
  await change({task: waiting});
  expect(view().typing).toBe(false);
  expect(words()).toContain('npm run migrate');
  expect(buttons('Approve once')).toHaveLength(1);
  expect(buttons('Deny')).toHaveLength(1);
  expect(buttons('Open Chat')).toHaveLength(0);
  expect(write).not.toHaveBeenCalled();
  expect(onClose).not.toHaveBeenCalled();
});

test('an action waits in the same card as in the chat', async () => {
  let confirm = () => {};
  onDecide.mockReturnValue(
    new Promise<void>(resolve => {
      confirm = resolve;
    }),
  );
  await open({ task: waiting });
  expect(words()).toEqual(
    expect.arrayContaining([
      'On Studio PC',
      'Allow this action?',
      'C:\\work\\website',
      'npm run migrate',
    ]),
  );
  await press('Approve once');
  await press('Approving…');
  expect(onDecide.mock.calls).toEqual([
    [{ what: 'allow-once', token: command.approval, request: 'r1' }],
  ]);
  await Renderer.act(async () => confirm());
  expect(words()).not.toContain('npm run migrate');
  // The computer has yet to say that the agent goes on. Nothing asks for an answer in the meantime.
  expect(buttons('Open Chat')).toHaveLength(0);
});

test('a native terminal prompt has no extra notice or Open Chat action', async () => {
  await open({ task: waiting, onDecide: undefined });
  expect(words()).not.toContain('npm run migrate');
  expect(words()).not.toContain('Claude Code is waiting for an answer.');
  expect(buttons('Open Chat')).toHaveLength(0);
  expect(onClose).not.toHaveBeenCalled();
});

test('a session that is no longer shared keeps its last screen and says why it stopped', async () => {
  await open();
  await draw({ data: 'x', reset: true, size: { cols: view().cols, rows: 40 } });
  await Renderer.act(async () => viewer.ended('This terminal is closed.'));
  await change({ task: undefined });
  expect(mockViews).toHaveLength(1);
  expect(words()).toEqual(
    expect.arrayContaining([
      'Claude Code · website',
      'This terminal is closed.',
    ]),
  );
});
