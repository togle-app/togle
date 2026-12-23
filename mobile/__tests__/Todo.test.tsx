import React from 'react';
import { Alert, Text, TextInput } from 'react-native';
import Renderer from 'react-test-renderer';
import { Todo } from '../src/Todo';

const mockStore = { read: jest.fn(), write: jest.fn() };
jest.mock('../src/account', () => ({ deviceStore: () => mockStore }));

type Item = { id: string; title: string; done: boolean };

async function show() {
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(
      <Todo userId="account" onOpen={jest.fn()} />,
    );
  });
  const words = () =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  const field = () =>
    tree.root
      .findAllByType(TextInput)
      .find(node => node.props.testID === 'todo-draft')!;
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
  const box = (title: string) =>
    tree.root.findAll(
      node =>
        node.props.accessibilityRole === 'checkbox' &&
        node.props.accessibilityLabel === title &&
        typeof node.props.onPress === 'function',
    )[0];
  return { tree, words, field, press, box };
}

beforeEach(() => {
  mockStore.read.mockReset();
  mockStore.write.mockReset();
});

test('search, filters and folding leave the local list and the task draft alone', async () => {
  mockStore.read.mockResolvedValue([
    {id:'a',title:'Verify checkout',done:false},
    {id:'b',title:'Publish docs',done:true},
  ]);
  const {tree,field,press,box} = await show();
  const findSearch = () => tree.root.findAllByType(TextInput).find(n=>n.props.accessibilityLabel==='Search tasks')!;
  try {
    await Renderer.act(()=>field().props.onChangeText('Draft for next week'));
    expect(box('Publish docs')).toBeUndefined();
    await press('Resolved · 1');
    expect(box('Publish docs')).toBeDefined();
    await press('Resolved · 1');
    expect(box('Publish docs')).toBeUndefined();
    await press('Search tasks');
    await Renderer.act(()=>findSearch().props.onChangeText('PUBLISH'));
    expect(box('Publish docs')).toBeDefined();
    expect(box('Verify checkout')).toBeUndefined();
    await press('Close search');
    expect(field().props.value).toBe('Draft for next week');
    await press('Filter tasks');
    await press('Open tasks');
    expect(box('Verify checkout')).toBeDefined();
    expect(box('Publish docs')).toBeUndefined();
    await press('Clear filter · Open tasks');
    expect(box('Publish docs')).toBeUndefined();
    await press('Resolved · 1');
    expect(box('Publish docs')).toBeDefined();
    await press('Suggested');
    expect(field()).toBeUndefined();
    await press('All');
    expect(field().props.value).toBe('Draft for next week');
    expect(mockStore.write).not.toHaveBeenCalled();
  } finally { await Renderer.act(()=>tree.unmount()); }
});

test('a to-do is on the list at the press, and what follows is written after it in order', async () => {
  mockStore.read.mockResolvedValue([]);
  const done: (() => void)[] = [];
  mockStore.write.mockImplementation(
    () => new Promise<void>(resolve => done.push(resolve)),
  );
  const { tree, words, field, press, box } = await show();
  await Renderer.act(async () => field().props.onChangeText('Send the notes'));
  await press('Add');
  // The phone has not finished writing: the to-do is there, and the box is ready for the next one.
  expect(mockStore.write).toHaveBeenCalledTimes(1);
  expect(words()).toContain('Send the notes');
  expect(field().props.value).toBe('');

  // Ticked while the first write is still on its way: shown at once, written once the first is done.
  await Renderer.act(async () => box('Send the notes').props.onPress());
  expect(box('Send the notes')).toBeUndefined();
  await press('Resolved · 1');
  expect(box('Send the notes').props.accessibilityState.checked).toBe(true);
  expect(mockStore.write).toHaveBeenCalledTimes(1);
  await Renderer.act(async () => done[0]());
  expect(mockStore.write).toHaveBeenCalledTimes(2);
  const written = mockStore.write.mock.calls[1][1] as Item[];
  expect(written).toEqual([
    expect.objectContaining({ title: 'Send the notes', done: true }),
  ]);
  await Renderer.act(async () => done[1]());
  await Renderer.act(() => tree.unmount());
});

test('a failed save keeps the visible edits and offers a retry', async () => {
  mockStore.read.mockResolvedValue([
    { id: 'a', title: 'Review the copy', done: false },
  ]);
  let refuse!: (failure: Error) => void;
  mockStore.write.mockImplementation(
    () => new Promise<void>((_resolve, reject) => (refuse = reject)),
  );
  const { tree, words, field, press } = await show();
  await Renderer.act(async () => field().props.onChangeText('Send the notes'));
  await press('Add');
  expect(words()).toEqual(
    expect.arrayContaining(['Send the notes', 'Review the copy']),
  );
  await Renderer.act(async () => refuse(new Error('no room')));
  expect(words()).toContain('Send the notes');
  expect(words()).toContain('Review the copy');
  expect(words()).toContain('Could not save your tasks. Try again.');
  mockStore.write.mockResolvedValue(undefined);
  await press('Retry save');
  expect(mockStore.write.mock.calls.at(-1)?.[1]).toEqual([
    expect.objectContaining({ title: 'Send the notes' }),
    expect.objectContaining({ title: 'Review the copy' }),
  ]);
  expect(words()).not.toContain('Could not save your tasks. Try again.');
  await Renderer.act(() => tree.unmount());
});

test('a newer edit is saved in the background even if the preceding write fails', async () => {
  mockStore.read.mockResolvedValue([]);
  let fail!: (error: Error) => void;
  mockStore.write
    .mockImplementationOnce(
      () =>
        new Promise<void>((_, reject) => {
          fail = reject;
        }),
    )
    .mockResolvedValue(undefined);
  const { tree, field, press, box } = await show();
  await Renderer.act(async () => field().props.onChangeText('Send the notes'));
  await press('Add');
  await Renderer.act(async () => box('Send the notes').props.onPress());
  await Renderer.act(async () => fail(new Error('no room')));
  expect(box('Send the notes')).toBeUndefined();
  await press('Resolved · 1');
  expect(box('Send the notes').props.accessibilityState.checked).toBe(true);
  expect(mockStore.write).toHaveBeenCalledTimes(2);
  expect(mockStore.write.mock.calls[1][1]).toEqual([
    expect.objectContaining({ title: 'Send the notes', done: true }),
  ]);
  await Renderer.act(() => tree.unmount());
});

test('removing a to-do names the item and only commits after confirmation', async () => {
  mockStore.read.mockResolvedValue([
    { id: 'a', title: 'Review the copy', done: false },
  ]);
  mockStore.write.mockResolvedValue(undefined);
  const confirm = jest.spyOn(Alert, 'alert').mockImplementation(() => {});
  const { tree, press, box } = await show();
  try {
    await press('Options for Review the copy');
    await press('Remove task');
    const [title, item, buttons] = confirm.mock.calls[0];
    expect([title, item]).toEqual(['Remove this task?', 'Review the copy']);
    expect(mockStore.write).not.toHaveBeenCalled();
    await Renderer.act(async () =>
      buttons?.find(button => button.style === 'destructive')?.onPress?.(),
    );
    expect(mockStore.write).toHaveBeenCalledWith('personal-todos-v1', []);
    expect(box('Review the copy')).toBeUndefined();
  } finally {
    confirm.mockRestore();
    await Renderer.act(() => tree.unmount());
  }
});

test('two row presses in one render keep both edits and submitting a draft twice adds it once', async () => {
  mockStore.read.mockResolvedValue([
    { id: 'a', title: 'First', done: false },
    { id: 'b', title: 'Second', done: false },
  ]);
  mockStore.write.mockResolvedValue(undefined);
  const { tree, field, box } = await show();
  try {
    await Renderer.act(async () => field().props.onChangeText('Third'));
    await Renderer.act(async () => {
      box('First').props.onPress();
      box('Second').props.onPress();
      field().props.onSubmitEditing();
      field().props.onSubmitEditing();
    });
    expect(mockStore.write.mock.calls.at(-1)?.[1]).toEqual([
      expect.objectContaining({ title: 'Third', done: false }),
      { id: 'a', title: 'First', done: true },
      { id: 'b', title: 'Second', done: true },
    ]);
  } finally { await Renderer.act(() => tree.unmount()); }
});

test('an unreadable stored entry offers recovery without overwriting the original list', async () => {
  mockStore.read.mockResolvedValue([null]);
  const { tree, words } = await show();
  try {
    expect(words()).toContain('Could not read your tasks on this phone.');
    expect(mockStore.write).not.toHaveBeenCalled();
  } finally { await Renderer.act(() => tree.unmount()); }
});
