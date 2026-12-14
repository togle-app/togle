import React from 'react';
import { Linking, Text } from 'react-native';
import Renderer from 'react-test-renderer';
import { ChatText } from '../src/ChatText';
import { ChatThread } from '../src/ChatThread';

test('a collapsed table in a terminal prompt is readable on the phone', async () => {
  const text = 'Compare | Device | State | |---|---| | Computer | Ready | | Phone | Offline |';
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<ChatThread answers={[]} activity={[{ kind: 'you', id: 1, text }]} />);
  });
  try {
    const cells = tree.root.findAllByType(Text).map(node => [node.props.children].flat(3).join(''));
    expect(cells).toEqual(expect.arrayContaining(['Device', 'State', 'Computer', 'Ready', 'Phone', 'Offline']));
  } finally {
    await Renderer.act(async () => tree.unmount());
  }
});

test('a link in Chat opens only a web address the desktop would open too', async () => {
  const open = jest.spyOn(Linking, 'openURL').mockResolvedValue(undefined);
  const text = [
    '[the site](https://example.com/docs)',
    '[looks like a bank](https://bank.example@evil.example/login)',
    '[write to us](mailto:team@example.com)',
    '[a file](file:///etc/passwd)',
  ].join(' and ');
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<ChatText text={text} />);
  });
  try {
    const links = tree.root.findAllByType(Text).filter(node => node.props.accessibilityRole === 'link');
    expect(links).toHaveLength(1);
    links[0].props.onPress();
    expect(open.mock.calls).toEqual([['https://example.com/docs']]);
    // An address with sign-in details inside, a mail link and a file link stay readable words.
    const words = JSON.stringify(tree.toJSON());
    for (const label of ['looks like a bank', 'write to us', 'a file']) expect(words).toContain(label);
  } finally {
    await Renderer.act(async () => tree.unmount());
    open.mockRestore();
  }
});
