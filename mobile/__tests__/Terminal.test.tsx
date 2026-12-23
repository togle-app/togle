import React from 'react';
import { Alert, BackHandler, Keyboard, Text } from 'react-native';
import Renderer from 'react-test-renderer';
import type { Recording } from '../src/terminal-tape';
import { LIGHT_TERMINAL } from '../../src/shared/terminal-colors';

const mockRecording = (cols: number): Recording => ({
  cols,
  rows: 40,
  play: [
    [0, `started at ${cols}. `],
    [1000, 'Do you want to proceed?'],
  ],
  answers: {
    allow: [[500, ' Applied.']],
    refuse: [[500, ' Interrupted.']],
  },
  box: { allow: [30, 3], refuse: [20, 3] },
});
const mockModule = {
  available: true,
  tapToType: true,
  recordings: [
    'agent-40',
    'agent-52',
    'agent-64',
    'test-40',
    'test-52',
    'test-64',
  ],
  recording: jest.fn(async (name: string) => {
    const [what, cols] = name.split('-');
    return JSON.stringify(
      what === 'agent'
        ? mockRecording(Number(cols))
        : { cols: Number(cols), rows: 40, play: [[0, 'pass 12']] },
    );
  }),
};
const mockHandles: Record<'write' | 'type' | 'press' | 'paste', jest.Mock>[] =
  [];
jest.mock('expo', () => ({
  requireOptionalNativeModule: () => mockModule,
  requireNativeView: () => {
    const { forwardRef, useImperativeHandle, useState } = require('react');
    const { View } = require('react-native');
    return forwardRef(function TogleTerminal(props: object, ref: unknown) {
      const [handle] = useState(() => {
        const made = {
          write: jest.fn().mockResolvedValue(undefined),
          type: jest.fn().mockResolvedValue(undefined),
          press: jest.fn().mockResolvedValue(undefined),
          paste: jest.fn().mockResolvedValue(undefined),
        };
        mockHandles.push(made);
        return made;
      });
      useImperativeHandle(ref, () => handle);
      return <View {...props} testID="terminal" />;
    });
  },
}));
// The phone's Light or Dark setting.
const mockScheme = jest.fn((): 'light' | 'dark' => 'light');
jest.mock('react-native/Libraries/Utilities/useColorScheme', () => ({
  __esModule: true,
  default: () => mockScheme(),
}));
jest.mock('../src/account', () => ({ account: undefined }));
jest.mock('../src/device-client', () => ({ createPhoneClient: jest.fn() }));
jest.mock('react-native-safe-area-context', () => {
  const { createContext } = require('react');
  const { View } = require('react-native');
  return {
    SafeAreaProvider: View,
    SafeAreaView: View,
    SafeAreaInsetsContext: createContext(null),
  };
});

let tree: Renderer.ReactTestRenderer | undefined;
beforeEach(() => {
  jest.useFakeTimers();
  mockHandles.length = 0;
});
afterEach(async () => {
  await Renderer.act(() => tree?.unmount());
  tree = undefined;
  jest.useRealTimers();
  jest.restoreAllMocks();
});

const { TerminalTrial } =
  require('../src/TerminalTrial') as typeof import('../src/TerminalTrial');
const onClose = jest.fn();
async function open() {
  onClose.mockClear();
  await Renderer.act(async () => {
    tree = Renderer.create(<TerminalTrial onClose={onClose} />);
  });
  await ready();
}
const view = () =>
  tree!.root.findAll(
    node => node.props.testID === 'terminal' && typeof node.type === 'string',
  )[0].props;
/** The native view says that it is laid out, and takes what was printed so far. */
async function ready() {
  await Renderer.act(async () => {
    view().onGrid({
      nativeEvent: { cols: view().cols, rows: view().rows ?? 44 },
    });
  });
}
const screen = () =>
  mockHandles[mockHandles.length - 1].write.mock.calls
    .map(call => call[0])
    .join('');
const words = () =>
  tree!.root
    .findAllByType(Text)
    .map(node => [node.props.children].flat().join(''));
const button = (label: string) =>
  tree!.root.findAll(
    node =>
      typeof node.props.onPress === 'function' &&
      [node.props.accessibilityLabel, node.props.title].includes(label),
  )[0];
const press = (label: string) =>
  Renderer.act(async () => button(label).props.onPress());
const pass = (ms: number) =>
  Renderer.act(async () => jest.advanceTimersByTime(ms));
const tapTerminal = () => Renderer.act(async () => view().onRequestInput());
const typed = (text: string) =>
  Renderer.act(async () => view().onInput({ nativeEvent: { text, data: '' } }));

test('the terminal is light or dark as the phone is, in the colours of the computer’s terminal', async () => {
  await open();
  expect(view().theme).toEqual({
    background: '#eef0f5',
    foreground: '#161a24',
    cursor: '#161a24',
    selection: '#c5ccf8',
    palette: LIGHT_TERMINAL.named,
    contrast: 4.5,
  });
  // Switched while the terminal shows: the same terminal takes the other colours.
  mockScheme.mockReturnValue('dark');
  await Renderer.act(async () => tree!.update(<TerminalTrial onClose={onClose} />));
  expect(view().theme).toEqual({
    background: '#0f1217',
    foreground: '#e6e8ee',
    cursor: '#e6e8ee',
    selection: '#3b4a6b',
    palette: undefined,
    contrast: 1,
  });
  expect(mockHandles).toHaveLength(1);
  mockScheme.mockReturnValue('light');
});

test('an agent opens at a readable width, only to watch, and asks in a card over its terminal', async () => {
  await open();
  expect(view()).toMatchObject({ cols: 52, rows: 40, typing: false });
  expect(screen()).toBe('started at 52. ');
  expect(words()).toContain('Working · recorded');
  expect(words()).not.toContain('npm run migrate');

  await pass(1000);
  expect(screen()).toBe('started at 52. Do you want to proceed?');
  expect(words()).toEqual(
    expect.arrayContaining([
      'Waiting for you · recorded',
      'On Studio PC',
      'website',
      'Allow this action?',
      'npm run migrate',
    ]),
  );

  await press('Approve once');
  await pass(500);
  expect(screen()).toMatch(/proceed\? Applied\.$/);
  expect(words()).toContain('Idle · recorded');
  expect(words()).not.toContain('npm run migrate');
});

test('a refusal takes the other end of the recording', async () => {
  await open();
  await pass(1000);
  await press('Deny');
  await pass(500);
  expect(screen()).toMatch(/proceed\? Interrupted\.$/);
});

test('the pill keeps every terminal going and says which one waits', async () => {
  await open();
  await press('test');
  await ready();
  expect(screen()).toBe('pass 12');
  expect(words()).toContain('Finished · recorded');
  await pass(1000);
  // The agent went on while another terminal was open. Its mark says that it asks, and its card waits with it.
  expect(words()).not.toContain('npm run migrate');
  await press('Claude Code · website, waiting for you');
  await ready();
  expect(screen()).toBe('started at 52. Do you want to proceed?');
  expect(words()).toContain('npm run migrate');
});

test('a pinch takes the same moment at the next text size', async () => {
  await open();
  await pass(1000);
  const pinch = async (step: number) => {
    await Renderer.act(async () =>
      view().onTextSize({ nativeEvent: { step } }),
    );
    await ready();
  };
  await pinch(1);
  expect(view().cols).toBe(40);
  expect(screen()).toBe('started at 40. Do you want to proceed?');
  await pinch(1);
  expect(view().cols).toBe(40);
  await press('Approve once');
  await pass(500);
  await pinch(-1);
  expect(view().cols).toBe(52);
  expect(screen()).toBe('started at 52. Do you want to proceed? Applied.');
});

/** Makes a function that puts the keyboard away, as the phone does. Call it before the page opens. */
function keyboardAway() {
  const listen = jest.spyOn(Keyboard, 'addListener');
  return () =>
    Renderer.act(async () =>
      listen.mock.calls
        .filter(([event]) => event === 'keyboardDidHide')
        .forEach(([, heard]) => heard({} as never)),
    );
}

test('keys go to the terminal only while typing, and putting the keyboard away ends it', async () => {
  const putAway = keyboardAway();
  await open();
  await tapTerminal();
  expect(view().typing).toBe(true);
  const handle = mockHandles[0];
  await press('Escape');
  expect(handle.press).toHaveBeenLastCalledWith('escape', []);
  await press('Shift Tab');
  expect(handle.press).toHaveBeenLastCalledWith('tab', ['shift']);
  await press('Control C');
  expect(handle.press).toHaveBeenLastCalledWith('c', ['ctrl']);
  await press('/');
  expect(handle.type).toHaveBeenLastCalledWith('/');
  await press('Paste');
  expect(handle.paste).toHaveBeenLastCalledWith(false);

  await press('Control');
  expect(view().modifiers).toEqual(['ctrl']);
  await Renderer.act(async () => view().onModifiersUsed());
  expect(view().modifiers).toEqual([]);

  await putAway();
  expect(view().typing).toBe(false);
  expect(button('Type in the terminal')).toBeUndefined();
  await tapTerminal();
  expect(view().typing).toBe(true);
  expect(view().modifiers).toEqual([]);
});

test('several lines are pasted only after a yes, and the question does not end typing', async () => {
  const putAway = keyboardAway();
  const ask = jest.spyOn(Alert, 'alert').mockImplementation(() => {});
  const answer = (text: string) =>
    Renderer.act(async () =>
      ask.mock.lastCall![2]!.find(choice => choice.text === text)!.onPress!(),
    );
  await open();
  await tapTerminal();
  const { paste } = mockHandles[0];

  await Renderer.act(async () => view().onUnsafePaste());
  await putAway();
  expect(view().typing).toBe(true);
  await answer('Cancel');
  expect(paste).not.toHaveBeenCalled();

  await Renderer.act(async () => view().onUnsafePaste());
  await putAway();
  await answer('Paste');
  expect(paste).toHaveBeenLastCalledWith(true);
  expect(view().typing).toBe(true);
  await putAway();
  expect(view().typing).toBe(false);
});

test('typed keys answer the question, then show in the agent’s own text box', async () => {
  await open();
  await tapTerminal();
  await pass(1000);
  await typed('1');
  await pass(500);
  expect(screen()).toMatch(/Applied\.$/);
  await typed('h');
  await typed('i');
  expect(screen()).toContain('\x1b[30;3H\x1b[Khi\x1b[7m \x1b[0m');
  await typed('\r');
  expect(screen()).toContain('Nothing is sent: a recording.');
});

test('a new terminal starts with the keyboard up and shows each key', async () => {
  await open();
  await press('New terminal');
  await ready();
  expect(view()).toMatchObject({ cols: 52, typing: true });
  expect(view().rows).toBeUndefined();
  expect(words()).toContain('Trial · nothing runs here');
  await typed('ls');
  await typed('\x7f');
  await typed('\x1b[A');
  await typed('\r');
  expect(screen()).toMatch(
    /\$ ls\x08 \x08\^\[\[A\r\n.*Nothing runs here.*\r\n.*\$ $/,
  );
});

test('Back, the arrow and Chat all leave the terminal', async () => {
  const listen = jest.spyOn(BackHandler, 'addEventListener');
  await open();
  const back = listen.mock.calls.find(
    ([event]) => event === 'hardwareBackPress',
  )![1];
  await Renderer.act(async () => {
    expect(back({} as never)).toBe(true);
  });
  await press('Close the terminal');
  await press('Chat');
  expect(onClose).toHaveBeenCalledTimes(3);
});

describe('the way in', () => {
  /** The whole app, loaded afresh with this native module, and what it shows first. */
  async function start(module: object | null) {
    jest.resetModules();
    const required = jest.fn();
    jest.doMock('expo', () => ({
      requireOptionalNativeModule: () => module,
      requireNativeView: () => () => null,
    }));
    jest.doMock('../src/TerminalTrial', () => {
      required();
      return { TerminalTrial: () => null };
    });
    const { createElement } = require('react') as typeof React;
    const { act, create } = require('react-test-renderer') as typeof Renderer;
    const native = require('react-native') as { Text: typeof Text };
    const App = (require('../App') as typeof import('../App')).default;
    let app!: Renderer.ReactTestRenderer;
    await act(async () => {
      app = create(createElement(App));
    });
    const labels = app.root
      .findAllByType(native.Text)
      .map(node => node.props.children);
    await act(() => app.unmount());
    return { labels, required };
  }

  test('a build with recorded terminals offers them', async () => {
    const { labels, required } = await start(mockModule);
    expect(labels).toContain('Terminal');
    expect(required).toHaveBeenCalledTimes(1);
  });

  test.each([
    ['an app older than the module', null],
    [
      'a release build, which carries no recordings',
      { ...mockModule, recordings: [] },
    ],
    ['a 32-bit phone', { ...mockModule, available: false }],
  ])('%s shows no way in and runs none of it', async (_name, module) => {
    const { labels, required } = await start(module);
    expect(labels).toContain('Sign in to your Togle account');
    expect(labels).not.toContain('Terminal');
    expect(required).not.toHaveBeenCalled();
  });
});
