import React from 'react';
import {
  Animated,
  AppState,
  BackHandler,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native';
import Renderer from 'react-test-renderer';
import App from '../App';
import { account, readPlan } from '../src/account';
import { config } from '../src/config.generated';
import { createPhoneClient } from '../src/device-client';
import { motion } from '../src/motion';
import { SignIn, signInProblem } from '../src/SignIn';
import { Button } from '../src/ui';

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
  config: { channel: 'production', accountUrl: '', relay: 'ws://test.invalid/v1' },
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

const PRO_REQUIRED = 'Togle Pro is required to connect your devices.';

async function openDevices(tree: Renderer.ReactTestRenderer) {
  const devices = tree.root.findAllByProps({accessibilityLabel:'Agents'})
    .find(node=>typeof node.props.onPress === 'function');
  expect(devices).toBeDefined();
  await Renderer.act(async()=>devices!.props.onPress());
}

// Record the requested native transitions. Test Renderer has no attached
// native views to animate. Motion.test.tsx drives these transitions directly.
function watchTransitions() {
  return jest.spyOn(Animated,'timing').mockImplementation(()=>({
    start:jest.fn(), stop:jest.fn(), reset:jest.fn(), _startNativeLoop:jest.fn(),
    _isUsingNativeDriver:()=>true,
  } as unknown as Animated.CompositeAnimation));
}

test('Free shows a single Pro requirement and the account sheet has no waitlist controls', async () => {
  jest.mocked(createPhoneClient).mockClear();
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<App />);
  });
  const words = () =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  try {
    expect(createPhoneClient).not.toHaveBeenCalled();
    expect(words()).toContain('Tasks');
    expect(words()).not.toContain(PRO_REQUIRED);
    await openDevices(tree);
    expect(words().filter(text => text === PRO_REQUIRED)).toHaveLength(1);
    expect(words()).not.toContain('Connect this phone');

    const accountButton = tree.root.findAll(
      node =>
        node.props.accessibilityLabel === 'Togle account' &&
        typeof node.props.onPress === 'function',
    )[0];
    await Renderer.act(async () => accountButton.props.onPress());
    expect(words()).toEqual(
      expect.arrayContaining(['test@example.test', 'Free', 'Sign out', 'Close']),
    );
    expect(words().some(text => typeof text === 'string' && /waitlist/i.test(text))).toBe(false);
  } finally {
    await Renderer.act(() => tree.unmount());
  }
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

test('a configured Dev build sends the test address to the local mailbox', async () => {
  const channel = jest.replaceProperty(config, 'channel', 'dev');
  const url = jest.replaceProperty(config, 'accountUrl', 'http://127.0.0.1:55431');
  const send = jest.mocked(account!.auth.signInWithOtp);
  send.mockReset().mockResolvedValueOnce({ error: null } as never);
  let tree!: Renderer.ReactTestRenderer;
  try {
    await Renderer.act(() => {
      tree = Renderer.create(<SignIn />);
    });
    const text = () => tree.root.findAllByType(Text).map(node => node.props.children).join(' ');
    expect(text()).toContain('Sign in to Togle Dev');
    expect(text()).not.toContain('Open setup guide');
    const email = tree.root.findAllByType(TextInput).find(node => node.props.testID === 'account-email')!;
    await Renderer.act(async () => email.props.onChangeText('dev@example.com'));
    const button = tree.root.findAllByType(Button).find(node => node.props.title === 'Email me a code')!;
    await Renderer.act(async () => button.props.onPress());
    expect(send).toHaveBeenCalledWith({ email: 'dev@example.com' });
    expect(text()).toContain('Check your Dev mailbox');
    expect(text()).toContain('http://127.0.0.1:55434');
  } finally {
    send.mockReset();
    channel.restore();
    url.restore();
    await Renderer.act(() => tree.unmount());
  }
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

test('sign-in validates the field, sends once from keyboard and button, and goes back to the same address', async () => {
  const send = jest.mocked(account!.auth.signInWithOtp);
  send.mockReset();
  let delivered!: () => void;
  send.mockImplementationOnce(
    () =>
      new Promise(resolve => {
        delivered = () => resolve({ error: null } as never);
      }),
  );
  const back = jest.spyOn(BackHandler, 'addEventListener');
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<SignIn />);
  });
  const input = () => tree.root.findAllByType(TextInput)[0];
  const button = (title: string) =>
    tree.root.findAllByType(Button).find(entry => entry.props.title === title);
  const shows = (value: string) =>
    tree.root.findAllByType(Text).some(entry => entry.props.children === value);
  try {
    await Renderer.act(async () => input().props.onChangeText('incomplete'));
    await Renderer.act(async () => button('Email me a code')!.props.onPress());
    expect(send).not.toHaveBeenCalled();
    expect(shows('Enter an email address, like you@example.com.')).toBe(true);
    await Renderer.act(async () =>
      input().props.onChangeText('person@example.test'),
    );
    expect(shows('Enter an email address, like you@example.com.')).toBe(false);
    await Renderer.act(async () => {
      input().props.onSubmitEditing();
      button('Email me a code')!.props.onPress();
    });
    expect(send).toHaveBeenCalledTimes(1);
    expect(button('Sending code…')?.props.disabled).toBe(true);
    expect(input().props.testID).toBe('account-code');
    await Renderer.act(async () => input().props.onChangeText('123456'));
    await Renderer.act(async () => delivered());
    expect(input().props.value).toBe('123456');
    await Renderer.act(async () => input().props.onChangeText('123'));
    await Renderer.act(async () => button('Sign in')!.props.onPress());
    expect(shows('Enter the full code from your email.')).toBe(true);
    await Renderer.act(async () => {
      expect(
        back.mock.calls.at(-1)?.[1]({
          type: 'hardwareBackPress',
          timeStamp: Date.now(),
        }),
      ).toBe(true);
    });
    expect(input().props.value).toBe('person@example.test');
    expect(button('Email me a code')).toBeDefined();
    expect(shows('Enter the full code from your email.')).toBe(false);
  } finally {
    await Renderer.act(() => tree.unmount());
    back.mockRestore();
  }
});

test('the top bar runs up under the status bar and the tabs run down under the gesture bar', async () => {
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
  expect(padded('Tasks', 'paddingBottom')).toContain(16);
  await Renderer.act(() => tree.unmount());
});

test.each([
  ['pro', 'Togle Pro'],
  ['beta', 'Pro beta access'],
] as const)('a returning Free user can pair after the account gets %s access', async (plan, label) => {
  mockKept.clear();
  const listen = jest.mocked(AppState.addEventListener);
  listen.mockClear();
  const phone = jest.mocked(createPhoneClient);
  phone.mockImplementation(({ onChange }) => {
    onChange({ standing: 'alone', link: 'off', devices: [] });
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
  let tree: Renderer.ReactTestRenderer | undefined;
  try {
    await Renderer.act(async () => {
      tree = Renderer.create(<App />);
    });
    const words = () =>
      tree!.root.findAllByType(Text).map(node => node.props.children);
    await openDevices(tree!);
    expect(words()).toContain(PRO_REQUIRED);
    expect(phone).not.toHaveBeenCalled();

    jest.mocked(readPlan).mockResolvedValueOnce(plan);
    await Renderer.act(async () => {
      for (const [event, listener] of listen.mock.calls)
        if (event === 'change') listener('active');
    });

    expect(words()).toContain('Connect this phone');
    expect(words()).not.toContain(PRO_REQUIRED);
    expect(phone).toHaveBeenCalledTimes(1);
    const accountButton = tree!.root.findAll(
      node =>
        node.props.accessibilityLabel === 'Togle account' &&
        typeof node.props.onPress === 'function',
    )[0];
    await Renderer.act(async () => accountButton.props.onPress());
    expect(words()).toContain(label);
  } finally {
    await Renderer.act(() => tree?.unmount());
    listen.mockClear();
    phone.mockReset();
    mockKept.clear();
  }
});

test('a slow or failed plan check leaves personal to-dos usable while remote access stays closed', async () => {
  mockKept.clear();
  jest.mocked(createPhoneClient).mockClear();
  let fail!: (error: Error) => void;
  jest.mocked(readPlan).mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => { tree = Renderer.create(<App />); });
  const tab = () => tree.root.findAll(node => node.props.accessibilityRole === 'tab' && node.props.accessibilityLabel === 'Tasks')[0];
  const draft = () => tree.root.findAllByType(TextInput).find(node => node.props.testID === 'todo-draft')!;
  try {
    await Renderer.act(async () => tab().props.onPress());
    await Renderer.act(async () => draft().props.onChangeText('Keep working locally'));
    await Renderer.act(async () => fail(new Error('Could not check your Togle plan. Try again.')));
    expect(draft().props.value).toBe('Keep working locally');
    expect(tab().props.accessibilityState.selected).toBe(true);
    expect(createPhoneClient).not.toHaveBeenCalled();
  } finally { await Renderer.act(() => tree.unmount()); }
});

test('the app opens on the plan it knew last time and asks the account service behind it', async () => {
  mockKept.set('mobile-plan-v2', 'pro');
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
    expect(words()).not.toContain(PRO_REQUIRED);
    // Its answer decides: the plan is Free now, and that is what is kept for the next start.
    await openDevices(tree);
    await Renderer.act(async () => answer('free'));
    expect(words()).toContain(PRO_REQUIRED);
    expect(words()).not.toContain('Connect this phone');
    expect(mockKept.get('mobile-plan-v2')).toBe('free');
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
  const moved = watchTransitions();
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
  type Changed = (event: string, session: unknown) => void;
  let changed!: Changed;
  const listened = jest
    .spyOn(account!.auth, 'onAuthStateChange')
    .mockImplementation(((handler: Changed) => {
      changed = handler;
      return { data: { subscription: { unsubscribe() {} } } };
    }) as never);
  motion.still = false;
  const moved = watchTransitions();
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<App />);
  });
  try {
    const words = () =>
      tree.root.findAllByType(Text).map(node => node.props.children);
    expect(words()).toContain('Tasks');
    // The offline tab animation is independent of page transitions.
    const pulse = { duration: 4000, isInteraction: false, useNativeDriver: true };
    expect(moved.mock.calls.map(call => call[1])).toMatchObject([pulse]);

    await Renderer.act(async () => changed('SIGNED_OUT', null));
    expect(words()).toContain('Sign in to your Togle account');
    expect(moved).toHaveBeenCalledTimes(2);
    expect(moved.mock.calls[1][1]).toMatchObject({
      toValue: 1,
      useNativeDriver: true,
    });

    await Renderer.act(async () =>
      changed('SIGNED_IN', {
        user: { id: 'account', email: 'test@example.test' },
      }),
    );
    expect(words()).toContain('Tasks');
    expect(moved).toHaveBeenCalledTimes(4);
    expect(moved.mock.calls.slice(2).map(call => call[1])).toEqual(expect.arrayContaining([
      expect.objectContaining(pulse),
      expect.objectContaining({ duration: motion.settle, useNativeDriver: true }),
    ]));
  } finally {
    await Renderer.act(() => tree.unmount());
    moved.mockRestore();
    listened.mockRestore();
    motion.still = true;
    mockKept.clear();
  }
});
