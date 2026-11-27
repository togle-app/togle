import React from 'react';
import { Animated, StyleSheet, Text, TextInput, View } from 'react-native';
import Renderer from 'react-test-renderer';
import App from '../App';
import { account, proWaitlist, readPlan } from '../src/account';
import { createPhoneClient } from '../src/device-client';
import { motion } from '../src/motion';
import { SignIn, signInProblem } from '../src/SignIn';

// What the phone's own storage holds for the account, as the app left it.
const mockKept = new Map<string, unknown>();
jest.mock('../src/account', () => {
  const session = { user: { id: 'account', email: 'test@example.test' } };
  return {
    account: {
      auth: {
        onAuthStateChange: () => ({
          data: { subscription: { unsubscribe() {} } },
        }),
        getSession: async () => ({ data: { session }, error: null }),
        startAutoRefresh() {},
        stopAutoRefresh() {},
        signOut: jest.fn(async () => ({ error: null })),
        signInWithOtp: jest.fn(),
        verifyOtp: jest.fn(),
      },
    },
    readPlan: jest.fn(async () => 'free'),
    proWaitlist: jest.fn(),
    deviceStore: () => ({
      read: async (key: string) => mockKept.get(key) ?? null,
      write: async (key: string, value: unknown) => {
        mockKept.set(key, value);
      },
    }),
    tokenFor: async () => 'test-token',
  };
});
jest.mock('../src/config.generated', () => ({
  config: { relay: 'ws://test.invalid/v1' },
}));
jest.mock('../src/device-client', () => ({ createPhoneClient: jest.fn() }));
jest.mock('react-native-safe-area-context', () => {
  const { createContext } = require('react');
  const Plain = require('react-native').View;
  // A phone with a status bar of 24 and a gesture bar of 16.
  return {
    SafeAreaProvider: Plain,
    SafeAreaView: Plain,
    SafeAreaInsetsContext: createContext({
      top: 24,
      bottom: 16,
      left: 0,
      right: 0,
    }),
  };
});

test('an account on the Free plan can join and leave the Pro waitlist, on the page and in the account sheet', async () => {
  const waitlist = jest.mocked(proWaitlist);
  waitlist.mockImplementation(async action => action === 'join');
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<App />);
  });
  const words = () =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  const buttons = (label: string) =>
    tree.root
      .findAll(node => typeof node.props.onPress === 'function')
      .filter(
        node =>
          node.props.accessibilityLabel === label ||
          node
            .findAllByType(Text)
            .some(child => child.props.children === label),
      );
  const press = (label: string) =>
    Renderer.act(async () => {
      expect(buttons(label).length).toBeGreaterThan(0);
      await buttons(label)[0].props.onPress();
    });

  // The Free plan pairs with no computer: the page says what Pro is for and how to hear about it.
  expect(createPhoneClient).not.toHaveBeenCalled();
  expect(waitlist).toHaveBeenLastCalledWith('status');
  expect(words()).toContain('See your agents with Togle Pro');
  expect(words()).not.toContain('You’re on the Pro waitlist.');

  await press('Join waitlist');
  expect(waitlist).toHaveBeenLastCalledWith('join');
  expect(words()).toContain('You’re on the Pro waitlist.');
  expect(buttons('Join waitlist')).toHaveLength(0);

  await press('View account');
  expect(words()).toContain('Togle account');
  expect(words()).toContain('test@example.test');
  expect(words()).toContain('Free');
  expect(words()).toContain('Close');
  expect(words()).not.toContain('Close account');
  // Once on the page, once in the sheet.
  expect(buttons('Leave waitlist').length).toBeGreaterThanOrEqual(2);

  await press('Leave waitlist');
  expect(waitlist).toHaveBeenLastCalledWith('leave');
  expect(words()).not.toContain('You’re on the Pro waitlist.');
  expect(buttons('Join waitlist').length).toBeGreaterThanOrEqual(2);
  await Renderer.act(() => tree.unmount());
});

test('a waitlist that does not answer offers to try again and keeps the rest of the page', async () => {
  const waitlist = jest.mocked(proWaitlist);
  waitlist.mockReset();
  waitlist.mockRejectedValueOnce(
    new Error('The Togle Pro waitlist is unavailable. Try again.'),
  );
  waitlist.mockResolvedValueOnce(true);
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<App />);
  });
  const words = () =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  expect(words()).toContain('See your agents with Togle Pro');
  expect(words()).toContain(
    'The Togle Pro waitlist is unavailable. Try again.',
  );
  const again = tree.root
    .findAll(node => typeof node.props.onPress === 'function')
    .find(node =>
      node
        .findAllByType(Text)
        .some(child => child.props.children === 'Try again'),
    );
  expect(again).toBeDefined();
  await Renderer.act(async () => again?.props.onPress());
  expect(waitlist).toHaveBeenLastCalledWith('status');
  expect(words()).toContain('You’re on the Pro waitlist.');
  await Renderer.act(() => tree.unmount());
});

test('sign-in problems are told in plain words', () => {
  expect(signInProblem({ code: 'otp_expired', status: 403 }, 'verify')).toBe(
    'That code is wrong or has expired. Check it, or ask for a new one.',
  );
  expect(
    signInProblem({ code: 'over_email_send_rate_limit', status: 429 }, 'send'),
  ).toBe('Wait a minute, then ask for a new code.');
  expect(
    signInProblem({ name: 'AuthRetryableFetchError', status: 0 }, 'send'),
  ).toBe('Could not reach Togle. Check your connection and try again.');
  expect(signInProblem({ code: 'email_address_invalid' }, 'send')).toBe(
    'Check the email address and try again.',
  );
  // Whatever else the account service says is not shown as it is.
  expect(
    signInProblem(new Error('Database error saving new user'), 'send'),
  ).toBe('Could not send the code. Try again.');
  expect(signInProblem(new Error('unexpected_failure'), 'verify')).toBe(
    'Sign-in did not finish. Try again.',
  );
  expect(signInProblem(undefined, 'verify')).toBe(
    'Sign-in did not finish. Try again.',
  );
});

test('the sign-in page tells a failed code in plain words, not as the account service wrote it', async () => {
  const send = jest.mocked(account!.auth.signInWithOtp);
  send.mockRejectedValueOnce(new Error('Database error saving new user'));
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<SignIn />);
  });
  const words = () =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  const email = tree.root
    .findAllByType(TextInput)
    .find(node => node.props.testID === 'account-email')!;
  await Renderer.act(async () => email.props.onChangeText('test@example.test'));
  const ask = tree.root
    .findAll(node => typeof node.props.onPress === 'function')
    .find(node =>
      node
        .findAllByType(Text)
        .some(child => child.props.children === 'Email me a code'),
    );
  await Renderer.act(async () => ask?.props.onPress());
  expect(send).toHaveBeenCalledTimes(1);
  expect(words()).toContain('Could not send the code. Try again.');
  expect(words()).not.toContain('Database error saving new user');
  await Renderer.act(() => tree.unmount());
});

test('asking for the code again says that a new one is on its way', async () => {
  const send = jest.mocked(account!.auth.signInWithOtp);
  send.mockReset();
  send.mockResolvedValue({ error: null } as never);
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<SignIn />);
  });
  const words = () =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  const press = (title: string) =>
    Renderer.act(async () => {
      const button = tree.root
        .findAll(node => typeof node.props.onPress === 'function')
        .find(node =>
          node
            .findAllByType(Text)
            .some(child => child.props.children === title),
        );
      expect(button).toBeDefined();
      await button?.props.onPress();
    });
  const email = tree.root
    .findAllByType(TextInput)
    .find(node => node.props.testID === 'account-email')!;
  await Renderer.act(async () => email.props.onChangeText('test@example.test'));
  await press('Email me a code');
  expect(words()).toContain('Check your email');
  expect(words()).not.toContain('A new code is on its way.');
  // The cursor is in the code's box without another press.
  const code = tree.root
    .findAllByType(TextInput)
    .find(node => node.props.testID === 'account-code')!;
  expect(code.props.autoFocus).toBe(true);
  await press('Resend code');
  expect(send).toHaveBeenCalledTimes(2);
  expect(words()).toContain('A new code is on its way.');
  await press('Use another address');
  expect(words()).not.toContain('A new code is on its way.');
  await Renderer.act(() => tree.unmount());
});

test('the top bar runs up under the status bar and the tabs run down under the gesture bar', async () => {
  jest.mocked(proWaitlist).mockResolvedValue(false);
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<App />);
  });
  const styleOf = (holds: string) => {
    const view = tree.root
      .findAllByType(View)
      .filter(node =>
        node.findAllByType(Text).some(child => child.props.children === holds),
      )
      .at(-1);
    return StyleSheet.flatten(view?.props.style);
  };
  // The innermost views that hold the name and the tabs are rows inside the bars: walk out to the padded ones.
  const padded = (holds: string, side: 'paddingTop' | 'paddingBottom') =>
    tree.root
      .findAllByType(View)
      .filter(node =>
        node.findAllByType(Text).some(child => child.props.children === holds),
      )
      .map(node => StyleSheet.flatten(node.props.style)?.[side])
      .filter(value => typeof value === 'number' && value > 0);
  expect(styleOf('Togle')).toBeDefined();
  expect(padded('Togle', 'paddingTop')).toContain(24);
  expect(padded('To-do', 'paddingBottom')).toContain(16);
  await Renderer.act(() => tree.unmount());
});

test('joining the waitlist shows at the press and goes back, with the reason, if it was not taken', async () => {
  const waitlist = jest.mocked(proWaitlist);
  waitlist.mockReset();
  let refuse!: (failure: Error) => void;
  waitlist.mockResolvedValueOnce(false);
  waitlist.mockImplementationOnce(
    () => new Promise<boolean>((_resolve, reject) => (refuse = reject)),
  );
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<App />);
  });
  const words = () =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  const join = tree.root
    .findAll(node => typeof node.props.onPress === 'function')
    .find(node =>
      node
        .findAllByType(Text)
        .some(child => child.props.children === 'Join waitlist'),
    );
  expect(join).toBeDefined();
  // The press is not waited for: the account service keeps its answer back.
  await Renderer.act(async () => {
    join?.props.onPress();
  });
  expect(waitlist).toHaveBeenLastCalledWith('join');
  expect(words()).toContain('You’re on the Pro waitlist.');
  await Renderer.act(async () =>
    refuse(new Error('The Togle Pro waitlist is unavailable. Try again.')),
  );
  expect(words()).not.toContain('You’re on the Pro waitlist.');
  expect(words()).toContain('Join waitlist');
  expect(words()).toContain(
    'The Togle Pro waitlist is unavailable. Try again.',
  );
  await Renderer.act(() => tree.unmount());
});

test('the app opens on the plan it knew last time and asks the account service behind it', async () => {
  jest.mocked(proWaitlist).mockResolvedValue(false);
  mockKept.set('plan-v1', 'pro');
  let answer!: (plan: 'free') => void;
  jest
    .mocked(readPlan)
    .mockImplementationOnce(
      () => new Promise<'free'>(resolve => (answer = resolve)),
    );
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    onChange({ standing: 'alone', link: 'off', devices: [] });
    return {
      ready: Promise.resolve(),
      pair: jest.fn(),
      joinInvitation: jest.fn(),
      cancelPair: jest.fn(),
      answer: jest.fn(),
      chat: jest.fn(),
      readReport: jest.fn(),
      close: jest.fn(),
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<App />);
  });
  try {
    const words = () =>
      tree.root.findAllByType(Text).map(node => node.props.children);
    // The account service has not answered: the app is open on what the plan allowed last time.
    expect(words()).toContain('Connect this phone');
    expect(words()).not.toContain('See your agents with Togle Pro');
    // Its answer decides: the plan is Free now, and that is what is kept for the next start.
    await Renderer.act(async () => answer('free'));
    expect(words()).toContain('See your agents with Togle Pro');
    expect(words()).not.toContain('Connect this phone');
    expect(mockKept.get('plan-v1')).toBe('free');
  } finally {
    await Renderer.act(() => tree.unmount());
    mockKept.clear();
    jest.mocked(createPhoneClient).mockReset();
  }
});

test('the step to the code’s page and back is a short movement, and the first page is simply there', async () => {
  const send = jest.mocked(account!.auth.signInWithOtp);
  send.mockReset();
  send.mockResolvedValue({ error: null } as never);
  motion.still = false;
  const moved = jest.spyOn(Animated, 'timing');
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<SignIn />);
  });
  try {
    const words = () =>
      tree.root.findAllByType(Text).map(node => node.props.children);
    const press = (title: string) =>
      Renderer.act(async () => {
        const button = tree.root
          .findAll(node => typeof node.props.onPress === 'function')
          .find(node =>
            node
              .findAllByType(Text)
              .some(child => child.props.children === title),
          );
        expect(button).toBeDefined();
        await button?.props.onPress();
      });
    expect(moved).not.toHaveBeenCalled();
    const email = tree.root
      .findAllByType(TextInput)
      .find(node => node.props.testID === 'account-email')!;
    await Renderer.act(async () =>
      email.props.onChangeText('test@example.test'),
    );
    expect(moved).not.toHaveBeenCalled();

    await press('Email me a code');
    expect(words()).toContain('Check your email');
    expect(moved).toHaveBeenCalledTimes(1);
    expect(moved.mock.calls[0][1]).toMatchObject({
      toValue: 1,
      useNativeDriver: true,
    });
    // Asked for again, the page is the same one: nothing moves.
    await press('Resend code');
    expect(moved).toHaveBeenCalledTimes(1);
    await press('Use another address');
    expect(words()).toContain('Sign in to your Togle account');
    expect(moved).toHaveBeenCalledTimes(2);
  } finally {
    await Renderer.act(() => tree.unmount());
    moved.mockRestore();
    motion.still = true;
  }
});

test('the first screen is simply there, and signing out or in fades the next one in', async () => {
  jest.mocked(proWaitlist).mockResolvedValue(false);
  type Changed = (event: string, session: unknown) => void;
  let changed!: Changed;
  const listened = jest
    .spyOn(account!.auth, 'onAuthStateChange')
    .mockImplementation(((handler: Changed) => {
      changed = handler;
      return { data: { subscription: { unsubscribe() {} } } };
    }) as never);
  motion.still = false;
  const moved = jest.spyOn(Animated, 'timing');
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<App />);
  });
  try {
    const words = () =>
      tree.root.findAllByType(Text).map(node => node.props.children);
    expect(words()).toContain('See your agents with Togle Pro');
    expect(moved).not.toHaveBeenCalled();

    await Renderer.act(async () => changed('SIGNED_OUT', null));
    expect(words()).toContain('Sign in to your Togle account');
    expect(moved).toHaveBeenCalledTimes(1);
    expect(moved.mock.calls[0][1]).toMatchObject({
      toValue: 1,
      useNativeDriver: true,
    });

    await Renderer.act(async () =>
      changed('SIGNED_IN', {
        user: { id: 'account', email: 'test@example.test' },
      }),
    );
    expect(words()).toContain('See your agents with Togle Pro');
    expect(moved).toHaveBeenCalledTimes(2);
  } finally {
    await Renderer.act(() => tree.unmount());
    moved.mockRestore();
    listened.mockRestore();
    motion.still = true;
    mockKept.clear();
  }
});
