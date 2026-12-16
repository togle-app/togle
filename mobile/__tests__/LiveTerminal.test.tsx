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
const slide = () => tree!.root.findAllByType(ScrollView)[0].props;
/** How many times wider than the phone the terminal is. */
const pages = () =>
  StyleSheet.flatten(slide().contentContainerStyle).width / 400;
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
  await Renderer.act(async () =>
    slide().onLayout({ nativeEvent: { layout: { width: 400 } } }),
  );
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
  expect(pages()).toBe(1);
  expect(words()).toEqual(
    expect.arrayContaining([
      'Claude Code · website',
      'Working · Studio PC',
    ]),
  );
  expect(watch).toHaveBeenCalledTimes(1);
});

test('a terminal that is open on the computer keeps its size and slides to the side', async () => {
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

  // The phone shows a readable part of it. A pinch shows more of it, up to the whole width, or larger text.
  const first = pages();
  expect(first).toBeGreaterThan(1);
  await pinch(-1);
  expect(pages()).toBeLessThan(first);
  for (let step = 0; step < 8; step++) await pinch(-1);
  expect(pages()).toBe(1);
  for (let step = 0; step < 12; step++) await pinch(1);
  expect(pages()).toBe(120 / 24);
  expect(mockViews).toHaveLength(2);

  // Someone makes the window there smaller.
  await draw({ data: 'narrow', reset: true, size: { cols: 90, rows: 25 } });
  await layOut();
  expect(view()).toMatchObject({ cols: 90, rows: 25 });
  expect(shown().show.mock.calls).toEqual([['narrow', false]]);
});

test('a terminal narrower than the phone fills the width, and its text grows from there', async () => {
  await open();
  await draw({ data: 'x', reset: true, size: { cols: 40, rows: 20 } });
  await layOut();
  expect(pages()).toBe(1);
  await pinch(1);
  expect(pages()).toBe(40 / 32);
});

test('there is no way to type here', async () => {
  await open();
  await draw({ data: 'x', reset: true, size: { cols: view().cols, rows: 40 } });
  expect(buttons('Type in the terminal')).toHaveLength(0);
  expect(buttons('New terminal')).toHaveLength(0);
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
  await press('Allow once');
  await press('Allowing…');
  expect(onDecide.mock.calls).toEqual([
    [{ what: 'allow-once', token: command.approval, request: 'r1' }],
  ]);
  await Renderer.act(async () => confirm());
  expect(words()).not.toContain('npm run migrate');
  // The computer has yet to say that the agent goes on. Nothing asks for an answer in the meantime.
  expect(buttons('Open Chat')).toHaveLength(0);
});

test('what this phone cannot decide is answered in Chat', async () => {
  await open({ task: waiting, onDecide: undefined });
  expect(words()).not.toContain('npm run migrate');
  expect(words()).toContain('Claude Code is waiting for an answer.');
  await press('Open Chat');
  expect(onClose).toHaveBeenCalledTimes(1);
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
