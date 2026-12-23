import React from 'react';
import {
  AccessibilityInfo,
  Animated,
  Dimensions,
  StyleSheet,
  Text,
} from 'react-native';
import Renderer from 'react-test-renderer';
import { ChatDock } from '../src/ChatDock';
import { ChatThread } from '../src/ChatThread';
import { createPhoneClient, type PhoneState } from '../src/device-client';
import { DeliveryTicks } from '../src/icons';
import { Appear, Motion, motion, Pop, Spin, Turn } from '../src/motion';
import type { PhoneActivity } from '../src/phone-report';
import type { SentMessage } from '../src/sent';
import { Sheet } from '../src/ui';
import { GeniMark } from '../src/geni/Common';
import { Workspace } from '../src/Workspace';

jest.mock('../src/account', () => ({
  deviceStore: () => ({
    read: async (key:string) => key==='personal-todos-v1'
      ? [{id:'release',title:'Review a release',done:false,session:'remote:host:session'}] : null,
    write: async () => {},
  }),
  tokenFor: async () => 'test-token',
}));
jest.mock('../src/config.generated', () => ({
  config: { relay: 'ws://test.invalid/v1' },
}));
jest.mock('../src/device-client', () => ({ createPhoneClient: jest.fn() }));

type Told = (result: { finished: boolean }) => void;
type Run = {
  value: Animated.Value;
  config: Animated.TimingAnimationConfig;
  going: boolean;
  /** Ends it the way the phone does: the value is where it was going, and whoever waited is told. */
  end(): void;
};
let runs: Run[] = [];

/**
 * Movement that does not end by itself. React Native's own stand-in for tests ends every movement the moment it
 * starts; here a test sees what was started, and says when it is over.
 */
function watchMovement() {
  runs = [];
  jest.spyOn(Animated, 'timing').mockImplementation((value, config) => {
    let told: Told | undefined;
    const tell = (finished: boolean) => {
      const callback = told;
      told = undefined;
      run.going = false;
      callback?.({ finished });
    };
    const run: Run = {
      value: value as Animated.Value,
      config,
      going: false,
      end() {
        if (!run.going) return;
        run.value.setValue(config.toValue as number);
        tell(true);
      },
    };
    runs.push(run);
    return {
      start(callback?: Told) {
        run.going = true;
        told = callback;
      },
      stop() {
        if (run.going) tell(false);
      },
      reset() {},
      _startNativeLoop() {},
      _isUsingNativeDriver: () => false,
    } as unknown as Animated.CompositeAnimation;
  });
  // Over when each part is over, and only then.
  jest.spyOn(Animated, 'parallel').mockImplementation(animations => {
    return {
      start(callback?: Told) {
        let left = animations.length;
        let all = true;
        for (const animation of animations)
          animation.start(({ finished }) => {
            all = all && finished;
            left -= 1;
            if (!left) callback?.({ finished: all });
          });
      },
      stop() {
        for (const animation of animations) animation.stop();
      },
      reset() {},
    } as unknown as Animated.CompositeAnimation;
  });
}

const going = () => runs.filter(run => run.going);
const finish = (which: Run[] = going()) =>
  Renderer.act(() => {
    for (const run of which) run.end();
  });

type Look = { opacity?: number; transform?: Record<string, number>[] };
// Native animations update their values without a React render. Inspect the
// value attached to the animated view, not the last paint in Test Renderer.
function currentStyle(node: Renderer.ReactTestInstance):Look {
  const style = StyleSheet.flatten(node.props.style) ?? {};
  const current = (value: number | {__getValue(): number}) =>
    typeof value === 'object' ? value.__getValue() : value;
  return {
    opacity: current(style.opacity),
    transform: style.transform?.map((part:Record<string,number>) =>
      Object.fromEntries(Object.entries(part).map(([name,value])=>[name,current(value)]))),
  };
}
const look = (tree: Renderer.ReactTestRenderer, testID: string) =>
  currentStyle(tree.root.findAllByType(Animated.View).find(node=>node.props.testID===testID)!);
const words = (tree: Renderer.ReactTestRenderer) =>
  tree.root.findAllByType(Text).map(node => node.props.children);

const onScreen: Renderer.ReactTestRenderer[] = [];
async function draw(element: React.ReactElement) {
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(element);
  });
  onScreen.push(tree);
  return tree;
}
const redraw = (
  tree: Renderer.ReactTestRenderer,
  element: React.ReactElement,
) =>
  Renderer.act(async () => {
    tree.update(element);
  });

// An ordinary phone, and a tablet. The test window of React Native is neither.
const phone = { width: 400, height: 856, scale: 2.5, fontScale: 1 };
const tablet = { width: 960, height: 880, scale: 2.5, fontScale: 1 };
const testWindow = {
  window: Dimensions.get('window'),
  screen: Dimensions.get('screen'),
};

beforeEach(() => {
  motion.still = false;
  Dimensions.set({ window: phone, screen: phone });
});
afterEach(() => {
  // Nothing of a test is left on the screen when the window gets its size back.
  Renderer.act(() => {
    for (const tree of onScreen.splice(0)) tree.unmount();
  });
  motion.still = true;
  Dimensions.set(testWindow);
  jest.restoreAllMocks();
  jest.useRealTimers();
});

test('a thing that settles in starts unseen below its place, and ends in it', async () => {
  watchMovement();
  const tree = await draw(
    <Appear testID="card" rise={14}>
      <Text>Sent</Text>
    </Appear>,
  );
  expect(look(tree, 'card')).toMatchObject({
    opacity: 0,
    transform: [{ translateY: 14 }],
  });
  expect(runs).toHaveLength(1);
  expect(runs[0].config).toMatchObject({
    toValue: 1,
    duration: motion.settle,
    useNativeDriver: true,
  });
  finish();
  expect(look(tree, 'card')).toMatchObject({
    opacity: 1,
    transform: [{ translateY: 0 }],
  });
});

test('a thing that is simply there starts no movement', async () => {
  watchMovement();
  const tree = await draw(
    <>
      <Appear on={false} testID="card">
        <Text>Read before</Text>
      </Appear>
      <Turn open>
        <Text>›</Text>
      </Turn>
    </>,
  );
  expect(runs).toHaveLength(0);
  expect(look(tree, 'card')).toMatchObject({
    opacity: 1,
    transform: [{ translateY: 0 }],
  });
});

test('an arrow turns when its fold opens, turns back when it shuts, and rests in between', async () => {
  watchMovement();
  const arrow = (open: boolean) => (
    <Turn open={open}>
      <Text>›</Text>
    </Turn>
  );
  const tree = await draw(arrow(false));
  await redraw(tree, arrow(true));
  expect(runs).toHaveLength(1);
  expect(runs[0].config).toMatchObject({
    toValue: 1,
    duration: motion.quick,
    useNativeDriver: true,
  });
  // Shut again before it had turned all the way: it turns back from where it is.
  await redraw(tree, arrow(false));
  expect(runs).toHaveLength(2);
  expect(runs[0].going).toBe(false);
  expect(runs[1].config.toValue).toBe(0);
  await redraw(tree, arrow(true));
  expect(runs).toHaveLength(3);
  finish();
  // Open and at rest: drawing it again starts nothing.
  await redraw(tree, arrow(true));
  expect(runs).toHaveLength(3);
});

test('a mark that changes gives a small bounce, and none when it first shows', async () => {
  watchMovement();
  const mark = (state: string) => (
    <Pop mark={state}>
      <Text>{state}</Text>
    </Pop>
  );
  const drawn = (tree: Renderer.ReactTestRenderer) =>
    currentStyle(tree.root.findAllByType(Animated.View)[0]);
  const tree = await draw(mark('sending'));
  expect(runs).toHaveLength(0);
  expect(drawn(tree).transform).toEqual([{ scale: 1 }]);
  await redraw(tree, mark('sent'));
  expect(runs).toHaveLength(1);
  expect(runs[0].config).toMatchObject({ toValue: 1, useNativeDriver: true });
  expect(drawn(tree).transform).toEqual([{ scale: 0.6 }]);
  finish();
  expect(drawn(tree).transform).toEqual([{ scale: 1 }]);
  // The same mark drawn again does not bounce.
  await redraw(tree, mark('sent'));
  expect(runs).toHaveLength(1);
});

test('with the phone set to remove animations nothing moves', async () => {
  watchMovement();
  jest
    .spyOn(AccessibilityInfo, 'isReduceMotionEnabled')
    .mockResolvedValue(true);
  let changed!: (reduced: boolean) => void;
  jest.spyOn(AccessibilityInfo, 'addEventListener').mockImplementation(((
    _event: string,
    handler: typeof changed,
  ) => {
    changed = handler;
    return { remove: jest.fn() };
  }) as never);
  const page = (card: boolean, state = 'sending') => (
    <Motion>
      {card && (
        <Appear testID="card">
          <Pop mark={state}>
            <Text>Sent</Text>
          </Pop>
        </Appear>
      )}
    </Motion>
  );
  const tree = await draw(page(false));
  await redraw(tree, page(true));
  await redraw(tree, page(true, 'sent'));
  expect(runs).toHaveLength(0);
  expect(look(tree, 'card')).toMatchObject({
    opacity: 1,
    transform: [{ translateY: 0 }],
  });
  // Switched off while the app is open: what is at rest stays at rest, what comes next moves again.
  Renderer.act(() => changed(false));
  expect(runs).toHaveLength(0);
  await redraw(tree, page(false));
  await redraw(tree, page(true));
  expect(runs).toHaveLength(1);
  expect(look(tree, 'card').opacity).toBe(0);
});

/** The sheet itself, as it is drawn right now. */
const sheetLook = (tree: Renderer.ReactTestRenderer) =>
  currentStyle(tree.root.findAll(node => node.props.accessibilityViewIsModal)[0]);
/** The phone has laid the sheet out and says how tall it is. */
const laidOut = (tree: Renderer.ReactTestRenderer, height: number) =>
  Renderer.act(() => {
    tree.root
      .findAll(node => node.props.accessibilityViewIsModal)[0]
      .props.onLayout({ nativeEvent: { layout: { height } } });
  });

test('a sheet comes up solid from below the edge by its own height, sinks away with what it held, and is then gone', async () => {
  jest.useFakeTimers();
  watchMovement();
  const close = jest.fn();
  const tree = await draw(
    <Sheet open onClose={close}>
      <Text>Options</Text>
    </Sheet>,
  );
  const untouchable = () =>
    tree.root.findAll(node => node.props.pointerEvents === 'none').length > 0;
  expect(words(tree)).toContain('Options');
  expect(untouchable()).toBe(false);
  // Not measured yet: it waits, unseen, and nothing has started.
  expect(runs).toHaveLength(0);
  expect(sheetLook(tree).opacity).toBe(0);
  // 320 tall: it starts 320 below its place.
  laidOut(tree, 320);
  expect(runs).toHaveLength(1);
  expect(runs[0].config).toMatchObject({
    toValue: 1,
    duration: motion.page,
    useNativeDriver: true,
  });
  expect(sheetLook(tree)).toMatchObject({
    opacity: 0,
    transform: [{ translateY: 320 }],
  });
  // One step up and it is solid: a sheet is never seen through.
  Renderer.act(() => runs[0].value.setValue(0.01));
  expect(sheetLook(tree).opacity).toBe(1);
  finish();
  expect(sheetLook(tree)).toMatchObject({
    opacity: 1,
    transform: [{ translateY: 0 }],
  });

  // Closed at the press: the one who opened it has nothing to show in it any more.
  await redraw(
    tree,
    <Sheet open={false} onClose={close}>
      {null}
    </Sheet>,
  );
  expect(words(tree)).toContain('Options');
  expect(untouchable()).toBe(true);
  expect(runs).toHaveLength(2);
  expect(runs[1].config).toMatchObject({
    toValue: 0,
    duration: motion.sink,
    useNativeDriver: true,
  });
  // It stays a little longer than the sinking takes, never shorter.
  Renderer.act(() => {
    jest.advanceTimersByTime(motion.sink + 59);
  });
  expect(words(tree)).toContain('Options');
  Renderer.act(() => {
    jest.advanceTimersByTime(1);
  });
  expect(tree.toJSON()).toBeNull();

  // Opened again it comes up from below once more.
  await redraw(
    tree,
    <Sheet open onClose={close}>
      <Text>Options</Text>
    </Sheet>,
  );
  laidOut(tree, 280);
  expect(runs).toHaveLength(3);
  expect(runs[2].config.toValue).toBe(1);
  expect(sheetLook(tree).transform).toEqual([{ translateY: 280 }]);
});

test('a sheet that is not measured in time comes up all the same', async () => {
  jest.useFakeTimers();
  watchMovement();
  const tree = await draw(
    <Sheet open onClose={() => {}}>
      <Text>Options</Text>
    </Sheet>,
  );
  Renderer.act(() => {
    jest.advanceTimersByTime(149);
  });
  expect(runs).toHaveLength(0);
  Renderer.act(() => {
    jest.advanceTimersByTime(1);
  });
  expect(runs).toHaveLength(1);
  expect(runs[0].config.toValue).toBe(1);
  finish();
  expect(sheetLook(tree)).toMatchObject({
    opacity: 1,
    transform: [{ translateY: 0 }],
  });
});

test('on a tablet the box fades in a little below its place', async () => {
  Dimensions.set({ window: tablet, screen: tablet });
  watchMovement();
  const tree = await draw(
    <Sheet open onClose={() => {}}>
      <Text>Options</Text>
    </Sheet>,
  );
  laidOut(tree, 320);
  expect(sheetLook(tree)).toMatchObject({
    opacity: 0,
    transform: [{ translateY: 16 }],
  });
  Renderer.act(() => runs[0].value.setValue(0.5));
  expect(sheetLook(tree)).toMatchObject({
    opacity: 0.5,
    transform: [{ translateY: 8 }],
  });
  finish();
  expect(sheetLook(tree)).toMatchObject({
    opacity: 1,
    transform: [{ translateY: 0 }],
  });
});

test('a sheet opened again while it sinks stays, with what it holds now', async () => {
  jest.useFakeTimers();
  watchMovement();
  const sheet = (open: boolean, text: string) => (
    <Sheet open={open} onClose={() => {}}>
      <Text>{text}</Text>
    </Sheet>
  );
  const tree = await draw(sheet(true, 'First'));
  laidOut(tree, 320);
  finish();
  await redraw(tree, sheet(false, 'Nothing'));
  Renderer.act(() => {
    jest.advanceTimersByTime(50);
  });
  await redraw(tree, sheet(true, 'Second'));
  expect(words(tree)).toEqual(['Second']);
  expect(runs.at(-1)?.config.toValue).toBe(1);
  Renderer.act(() => {
    jest.advanceTimersByTime(5_000);
  });
  expect(words(tree)).toEqual(['Second']);
  expect(
    tree.root.findAll(node => node.props.pointerEvents === 'none'),
  ).toHaveLength(0);
});

test('with no movement a closed sheet is gone at the press', async () => {
  motion.still = true;
  watchMovement();
  const tree = await draw(
    <Sheet open onClose={() => {}}>
      <Text>Options</Text>
    </Sheet>,
  );
  expect(words(tree)).toContain('Options');
  // In its place and solid at once, measured or not.
  expect(sheetLook(tree)).toMatchObject({
    opacity: 1,
    transform: [{ translateY: 0 }],
  });
  await redraw(
    tree,
    <Sheet open={false} onClose={() => {}}>
      <Text>Options</Text>
    </Sheet>,
  );
  expect(tree.toJSON()).toBeNull();
  expect(runs).toHaveLength(0);
});

const line = (
  kind: PhoneActivity['kind'],
  id: number,
  text: string,
): PhoneActivity => ({ kind, id, text });
const written = (id: string, text: string): SentMessage => ({
  id,
  text,
  at: 1,
  known: [],
  phase: 'sending',
});
const thread = (activity: PhoneActivity[], sent: SentMessage[] = []) => (
  <ChatThread activity={activity} answers={[]} agent="Codex" sent={sent} />
);
/** The rise of each line that settles in, in the order they are shown. */
const settling = (tree: Renderer.ReactTestRenderer) =>
  tree.root.findAllByType(Appear).map(node => node.props.rise);

test('what a conversation shows at first is simply there, and what comes after settles in', async () => {
  watchMovement();
  const readReplyTime = jest.fn(() => 1_700_000_000_000);
  const reply = {
    ...line('agent', 2, 'On it'),
    get at() {
      return readReplyTime();
    },
  };
  const first = [line('you', 1, 'Start'), reply];
  const tree = await draw(thread(first));
  expect(settling(tree)).toEqual([]);
  expect(readReplyTime).toHaveBeenCalled();
  readReplyTime.mockClear();

  // A reply comes in.
  const later = [...first, line('agent', 3, 'Done')];
  await redraw(tree, thread(later));
  expect(settling(tree)).toEqual([6]);
  expect(readReplyTime).not.toHaveBeenCalled();
  // Read again with nothing new: the lines that were there do not start to move.
  await redraw(tree, thread(later.map(entry => ({ ...entry }))));
  expect(settling(tree)).toEqual([6]);

  // A message written here comes in from further down.
  await redraw(tree, thread(later, [written('m1', 'Thanks')]));
  expect(settling(tree)).toEqual([6, 14]);

  // The computer's record shows it: the line takes the place of the card, without a movement.
  await redraw(tree, thread([...later, line('you', 4, 'Thanks')]));
  expect(settling(tree)).toEqual([6]);
  expect(tree.root.findAllByProps({ testID: 'chat-prompt' })).not.toHaveLength(
    0,
  );
});

test('the first lines the computer sends are simply there, a message written before them settles in', async () => {
  watchMovement();
  const tree = await draw(thread([]));
  await redraw(tree, thread([], [written('m1', 'Are you there?')]));
  expect(settling(tree)).toEqual([14]);

  const record = [line('you', 1, 'Start'), line('agent', 2, 'On it')];
  await redraw(tree, thread(record, [written('m1', 'Are you there?')]));
  expect(settling(tree)).toEqual([14]);

  await redraw(
    tree,
    thread(
      [...record, line('work', 3, '2 steps: read 1 file, ran 1 command')],
      [written('m1', 'Are you there?')],
    ),
  );
  expect(settling(tree)).toEqual([6, 14]);
});

const state: PhoneState = {
  standing: 'member',
  link: 'member',
  connection: 'on',
  devices: [
    {
      device: 'host',
      name: 'Work laptop',
      role: 'computer',
      online: true,
      canAct: true,
      tasks: [
        {
          key: 'session',
          agent: 'Codex',
          title: 'Review a release',
          folder: 'website',
          state: 'waiting',
          line: '',
          mine: true,
          pending: [
            {
              id: 'question',
              kind: 'question',
              question: 'Which release?',
              choices: ['Beta', 'Stable'],
            },
          ],
        },
      ],
    },
  ],
};

async function workspace() {
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    onChange(state);
    return {
      ready: Promise.resolve(),
      joinInvitation: jest.fn(),
      cancelPair: jest.fn(),
      answer: jest.fn(),
      chat: jest.fn(),
      readReport: jest.fn(),
      close: jest.fn(),
    };
  });
  const tree = await draw(
    <Workspace userId="account" email="test@example.test" plan="pro" />,
  );
  const button = (label: string) => {
    const all = tree.root.findAll(
      node => typeof node.props.onPress === 'function',
    );
    return (
      all.find(node => node.props.accessibilityLabel === label) ??
      all.find(node =>
        node.findAllByType(Text).some(child => child.props.children === label),
      )
    );
  };
  const press = (label: string) =>
    Renderer.act(async () => {
      const target = button(label);
      expect(target).toBeDefined();
      await target?.props.onPress();
    });
  /** Whether the page that holds this button takes presses. */
  const inUse = (label: string) => {
    let node = button(label)?.parent;
    while (node && node.props.pointerEvents === undefined) node = node.parent;
    return node?.props.pointerEvents === 'auto';
  };
  return { tree, button, press, inUse };
}

test('Geni runs three distinct native orbits and a glow, rests offline and stops on pause or reduced motion', async () => {
  watchMovement();
  const tree = await draw(<GeniMark status="online" compact />);
  const periods = () => going().map(run => run.config.duration);
  expect(periods()).toEqual([3000, 4500, 7200, 9000]);
  expect(going().every(run => run.config.useNativeDriver && run.config.isInteraction === false)).toBe(true);
  await redraw(tree, <GeniMark status="online" compact />);
  expect(runs).toHaveLength(4);
  await redraw(tree, <GeniMark status="offline" compact />);
  expect(periods()).toEqual([4000]);
  await redraw(tree, <GeniMark status="paused" compact />);
  expect(periods()).toEqual([]);
  motion.still = true;
  await redraw(tree, <GeniMark status="online" compact />);
  expect(periods()).toEqual([]);
});

test('one page gives way before the next shows, and a closed session stays until it has left', async () => {
  watchMovement();
  const { tree, button, press, inUse } = await workspace();
  // Only Geni's offline pulse runs at launch. The lists appear immediately.
  expect(runs).toHaveLength(1);
  const [pulse] = runs;
  expect(pulse.config).toMatchObject({ duration: 4000, isInteraction: false });
  const transitions = () => going().filter(run => run !== pulse);

  await press('Tasks');
  finish(transitions());
  await press('Open Review a release');
  expect(inUse('Back to Tasks')).toBe(true);
  const timing = (to: number) =>
    transitions()
      .filter(run => run.config.toValue === to)
      .map(run => [run.config.delay ?? 0, run.config.duration]);
  // What leaves goes at once and is soon gone. What comes waits until it is gone, and both are done in the time a
  // page takes.
  expect(timing(0)).toEqual([
    [0, motion.leave],
    [0, motion.leave],
  ]);
  expect(timing(1)).toEqual([
    [motion.leave, motion.page - motion.leave],
    [motion.leave, motion.page - motion.leave],
  ]);
  finish(transitions());

  // Closed at the press: the list is the page in use. The session is still drawn, on its way out.
  await press('Back to Tasks');
  expect(inUse('Filter tasks')).toBe(true);
  expect(button('Back to Tasks')).toBeDefined();
  expect(inUse('Back to Tasks')).toBe(false);
  // The list being in its place does not take the session away. Its own leaving does.
  finish(transitions().filter(run => run.config.toValue === 1));
  expect(button('Back to Tasks')).toBeDefined();
  finish(transitions());
  expect(button('Back to Tasks')).toBeUndefined();

  // Every movement runs on the phone's drawing thread.
  expect(runs.length).toBeGreaterThan(0);
  expect(runs.every(run => run.config.useNativeDriver)).toBe(true);
  await Renderer.act(() => tree.unmount());
});

test('with no movement a closed session is gone at the press', async () => {
  motion.still = true;
  watchMovement();
  const { tree, button, press } = await workspace();
  await press('Tasks');
  await press('Open Review a release');
  expect(button('Back to Tasks')).toBeDefined();
  await press('Back to Tasks');
  expect(button('Back to Tasks')).toBeUndefined();
  expect(runs).toHaveLength(0);
  await Renderer.act(() => tree.unmount());
});

test('a clock that becomes a tick, and Stop that becomes the send arrow, give a small bounce', async () => {
  watchMovement();
  const ticks = await draw(<DeliveryTicks state="sending" />);
  expect(runs).toHaveLength(0);
  await redraw(ticks, <DeliveryTicks state="sent" />);
  expect(runs).toHaveLength(1);

  const dock = (text: string) => (
    <ChatDock
      agent="Codex"
      draft={{ text }}
      waiting={false}
      stop={() => {}}
      status=""
      error=""
      onChange={() => {}}
      onRemoveQuote={() => {}}
      onSend={() => {}}
    />
  );
  const tree = await draw(dock(''));
  expect(runs).toHaveLength(1);
  // The first letter written: the send arrow takes Stop's place.
  await redraw(tree, dock('H'));
  expect(runs).toHaveLength(2);
  await redraw(tree, dock('Hi'));
  expect(runs).toHaveLength(2);
  // The box emptied again: Stop is back.
  await redraw(tree, dock(''));
  expect(runs).toHaveLength(3);
});

test('the working mark turns for as long as there is work, and rests with animations removed', async () => {
  const turning = { start: jest.fn(), stop: jest.fn(), reset: jest.fn() };
  const loop = jest
    .spyOn(Animated, 'loop')
    .mockReturnValue(turning as unknown as Animated.CompositeAnimation);
  watchMovement();
  const mark = (on: boolean) => (
    <Spin on={on}>
      <Text>Working</Text>
    </Spin>
  );
  const tree = await draw(mark(true));
  expect(loop).toHaveBeenCalledTimes(1);
  expect(turning.start).toHaveBeenCalledTimes(1);
  expect(runs[0].config).toMatchObject({ toValue: 1, useNativeDriver: true });
  // The work is over: the mark stops turning.
  await redraw(tree, mark(false));
  expect(turning.stop).toHaveBeenCalledTimes(1);
  expect(loop).toHaveBeenCalledTimes(1);
  await Renderer.act(() => tree.unmount());

  motion.still = true;
  const resting = await draw(mark(true));
  expect(loop).toHaveBeenCalledTimes(1);
  await Renderer.act(() => resting.unmount());
});
