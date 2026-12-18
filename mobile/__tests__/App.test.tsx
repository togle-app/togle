/**
 * @format
 */

import React from 'react';
import ReactTestRenderer from 'react-test-renderer';
import { Text } from 'react-native';
import App from '../App';
import { config } from '../src/config.generated';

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

test('opens sign-in when the account has not been configured', async () => {
  let tree!: ReactTestRenderer.ReactTestRenderer;
  await ReactTestRenderer.act(() => {
    tree = ReactTestRenderer.create(<App />);
  });
  const labels = tree.root.findAllByType(Text).map(node => node.props.children);
  expect(labels).toContain('Sign in to your Togle account');
  expect(labels).toContain(
    'Togle account sign-in is unavailable in this build.',
  );
  await ReactTestRenderer.act(() => tree.unmount());
});

test.each([
  ['dev', 'Togle Dev'],
  ['beta', 'Togle Beta'],
  ['production', 'Togle'],
])('shows the %s app name before sign-in', async (channel, name) => {
  const setting = jest.replaceProperty(config, 'channel', channel);
  let tree!: ReactTestRenderer.ReactTestRenderer;
  try {
    await ReactTestRenderer.act(() => {
      tree = ReactTestRenderer.create(<App />);
    });
    const labels = tree.root.findAllByType(Text).map(node => node.props.children);
    expect(labels).toContain(name);
    if (channel === 'dev') {
      expect(labels).toContain('Sign in to Togle Dev');
      expect(labels.join(' ')).toContain('open Agents to pair');
    }
  } finally {
    setting.restore();
    await ReactTestRenderer.act(() => tree.unmount());
  }
});
