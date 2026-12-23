import React from 'react';
import { AppState, ScrollView, Text, TextInput, View, type AppStateStatus } from 'react-native';
import Renderer from 'react-test-renderer';
import { CameraView } from 'expo-camera';
import { Workspace } from '../src/Workspace';
import { Session as SessionView } from '../src/Session';
import { Agents as AgentsView } from '../src/Agents';
import { createPhoneClient, type PhoneChatAction, type PhoneReply, type PhoneState } from '../src/device-client';
import type { PhoneQuery, PhoneReport } from '../src/phone-report';

let mockTodos: {id:string;session:string;title:string;done:boolean}[] = [];
const mockWrite = jest.fn();
jest.mock('../src/account', () => ({
  deviceStore: () => ({
    read: async (key:string) => key==='personal-todos-v1' ? mockTodos : null,
    write: mockWrite,
  }),
  tokenFor: async () => 'test-token',
}));
jest.mock('../src/config.generated', () => ({
  config: { relay: 'ws://test.invalid/v1' },
}));
jest.mock('../src/device-client', () => ({ createPhoneClient: jest.fn() }));
let mockShowsTerminals = true;
jest.mock('../src/terminal', () => ({ canShowTerminals: () => mockShowsTerminals }));
jest.mock('../src/TerminalView', () => {
  const { forwardRef, useImperativeHandle } = require('react');
  const { View: Native } = require('react-native');
  return { TerminalView: forwardRef((props: object, ref: unknown) => {
    useImperativeHandle(ref, () => ({}));
    return <Native {...props} testID="terminal" />;
  }) };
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

function saveTasks(...devices:PhoneState['devices']) {
  mockTodos = devices.flatMap(host=>host.tasks.map(task=>({
    id:host.device+'-'+task.key,session:'remote:'+host.device+':'+task.key,title:task.title,done:false,
  })));
}
beforeEach(()=>{
  mockWrite.mockReset();
  saveTasks(state.devices[0]);
});

test('only saved tasks open chat, and a local assignment stays with the selected computer', async()=>{
  const host = state.devices[0];
  const session = {...host.tasks[0],state:'working' as const,pending:[],title:'Check invoices'};
  const second = {...host,device:'second',name:'Home computer',tasks:[session]};
  const connected = {...state,devices:[host,second]};
  saveTasks(host);
  jest.mocked(createPhoneClient).mockImplementation(({onChange})=>{
    onChange(connected);
    return {ready:Promise.resolve(),joinInvitation:jest.fn(),cancelPair:jest.fn(),answer:jest.fn(),
      chat:jest.fn(),readReport:jest.fn(),close:jest.fn()};
  });
  let tree!:Renderer.ReactTestRenderer;
  await Renderer.act(async()=>{tree=Renderer.create(<Workspace userId="account" email="test@example.test" plan="pro"/>);});
  const target = (label:string)=>tree.root.findAll(node=>node.props.accessibilityLabel===label &&
    typeof node.props.onPress==='function')[0];
  const press = (label:string)=>Renderer.act(async()=>{
    const button=target(label) ?? tree.root.findAll(node=>typeof node.props.onPress==='function' &&
      node.findAllByType(Text).some(child=>child.props.children===label))[0];
    expect(button).toBeDefined();
    await button.props.onPress();
  });
  const agent = ()=>Renderer.act(async()=>tree.root.findByType(AgentsView).props.onOpen(second,session));
  try {
    expect(target('Open Review a release')).toBeDefined();
    expect(target('Open Check invoices')).toBeUndefined();
    await press('Agents');
    await agent();
    expect(target('Open task')).toBeUndefined();
    await press('Tasks');
    expect(tree.root.findAllByProps({testID:'task-review-header'})).toHaveLength(0);
    expect(target('Open Check invoices')).toBeUndefined();
    await press('Agents');
    await agent();
    await press('Session details');
    await press('Make task');
    expect(mockWrite).toHaveBeenLastCalledWith('personal-todos-v1',[
      expect.objectContaining({title:'Check invoices',session:'remote:second:session',done:false}),mockTodos[0],
    ]);
    const view=()=>tree.root.findByType(SessionView);
    expect(view().props.host.device).toBe('second');
    expect(view().props.terminalShown).toBe(false);
    expect(target('YOLO mode')).toBeUndefined();
    const heading=tree.root.findAllByProps({testID:'task-review-heading'})[0];
    expect(heading.findAllByType(Text).map(node=>node.props.children)).toEqual(
      expect.arrayContaining(['Check invoices','Working','Home computer','Codex']));
    const fixed=heading.findAll(node=>typeof node.type==='string' && node.props.testID==='working-dots')[0];
    expect(fixed.children).toHaveLength(12);
    expect(fixed.props.style).not.toHaveProperty('transform');
    await press('Mark as done');
    expect(view().props.review.row.item.done).toBe(true);
    await press('Undo');
    expect(view().props.review.row.item.done).toBe(false);
    await press('Open agent');
    expect(view().props.terminalShown).toBe(true);
    expect(view().props.host.device).toBe('second');
    await press('Open task');
    await press('Back to Tasks');
    await press('Open Review a release');
    expect(view().props.host.device).toBe('host');
  } finally {await Renderer.act(()=>tree.unmount());}
});

test('opens a task reply and preserves the device filter, usage fold and session across tabs', async () => {
  const answer = jest.fn().mockResolvedValue(undefined);
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    onChange(state);
    return {
      ready: Promise.resolve(),
      joinInvitation: jest.fn(),
      cancelPair: jest.fn(),
      answer,
      chat: jest.fn(),
      readReport: jest.fn(),
      close: jest.fn(),
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(
      <Workspace userId="account" email="test@example.test" plan="pro" />,
    );
  });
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

  expect(createPhoneClient).toHaveBeenCalled();
  expect(button('Agents')).toBeDefined();
  await press('Agents');
  expect(button('Agent usage')?.props.accessibilityState.expanded).toBe(false);
  await press('Agent usage');
  await press('Waiting 1');
  await press('Tasks');
  await press('Open Review a release');
  expect(button('Tasks')?.props.accessibilityState.selected).toBe(true);
  expect(button('Back to Tasks')).toBeDefined();

  await press('Inbox');
  await press('Tasks');
  await press('Stable');
  expect(answer).toHaveBeenCalledWith('host', 'session', 'question', 1);
  await press('Back to Tasks');
  await press('Agents');
  expect(button('Agent usage')?.props.accessibilityState.expanded).toBe(true);
  expect(button('Waiting 1')?.props.accessibilityState.selected).toBe(true);
  await press('Tasks');
  expect(button('Open Review a release')).toBeDefined();
  expect(tree.root.findByType(AgentsView).props.active).toBe(false);
  await Renderer.act(() => tree.unmount());
});

test('Tasks filters by device and project, Agents combines permitted usage, and switching tabs keeps both lists', async () => {
  const source = (device:string, name:string, title:string, at:number) => ({
    ...state.devices[0], device, name, phoneReports:true, agentUsage:true,
    tasks:[{...state.devices[0].tasks[0], key:'same-id', title, pending:[], state:'working' as const,
      folder:device==='a'?'Website':'website', updatedAt:at}],
  });
  const first = source('a','Laptop','Read tests',100);
  const second = source('b','Server','Publish branch',200);
  const extra = {...source('c','Home','Check a ticket',20), agentUsage:false};
  extra.tasks[0].folder='notes';
  saveTasks(first,second,extra);
  let update!:(value:PhoneState)=>void;
  const readReport = jest.fn(async (host:string,query:PhoneQuery) => {
    if (query.kind!=='usage') throw new Error('Unavailable in fixture');
    const total = host==='a'?120:host==='b'?340:9999;
    return {kind:'usage' as const,agents:[{runner:host==='b'?'codex-p-01234567890123456789':'codex',name:'Codex',
      usage:{readings:[String(total)+' tokens · Last 7 days'],limits:[],measured:{kind:'tokens' as const,period:'7d' as const,total}}}]};
  });
  jest.mocked(createPhoneClient).mockImplementation(({onChange})=>{
    update=onChange;
    onChange({...state,devices:[first,second,extra]});
    return {ready:Promise.resolve(),joinInvitation:jest.fn(),cancelPair:jest.fn(),
      answer:jest.fn(),chat:jest.fn(),readReport,close:jest.fn()};
  });
  let tree!:Renderer.ReactTestRenderer;
  await Renderer.act(async()=>{tree=Renderer.create(<Workspace userId="account" email="test@example.test" plan="pro"/>);});
  const press = (label:string) => Renderer.act(async()=>{
    const button=tree.root.findAll(node=>typeof node.props.onPress==='function' && node.props.accessibilityLabel===label)[0];
    expect(button).toBeDefined();
    await button.props.onPress();
  });
  const visible = () => tree.root.findAllByType(Text).map(t=>t.props.children);
  const titles = () => tree.root.findAll(node=>node.props.testID==='task-group-Important')[0]
    .findAllByType(Text).map(t=>t.props.children).filter(x=>['Read tests','Publish branch','Check a ticket'].includes(x));
  try {
    expect(titles()).toEqual(['Publish branch','Read tests','Check a ticket']);
    const streamed = {...first,tasks:[{...first.tasks[0],line:'Checking files',updatedAt:500}]};
    await Renderer.act(async()=>update({...state,devices:[streamed,second,extra]}));
    expect(titles()[0]).toBe('Publish branch');
    const completed = {...streamed,tasks:[{...streamed.tasks[0],state:'idle' as const}]};
    await Renderer.act(async()=>update({...state,devices:[completed,second,extra]}));
    expect(titles()[0]).toBe('Read tests');
    expect(visible()).toContain('Ready for review');
    await press('Filter tasks');
    await press('website');
    expect(titles()).toEqual(['Read tests','Publish branch']);
    await press('Filter tasks');
    await press('Server');
    expect(titles()).toEqual(['Publish branch']);
    await press('Open Publish branch');
    expect(tree.root.findByType(SessionView).props.host.device).toBe('b');
    await press('Back to Tasks');
    expect(titles()).toEqual(['Publish branch']);
    await press('Agents');
    await press('Agent usage');
    const totals = () => tree.root.findAllByProps({testID:'combined-usage'})[0].findAllByType(Text).map(t=>t.props.children);
    expect(totals()).toContain('460 tokens');
    expect(readReport.mock.calls.filter(([,q])=>q.kind==='usage').map(([id])=>id).sort()).toEqual(['a','b']);
    await press('By agent');
    expect(visible()).toContain('2 devices');
    expect(visible().filter(text=>text==='460 tokens')).toHaveLength(2);
    await Renderer.act(async()=>update({...state,devices:[completed,{...second,online:false},extra]}));
    expect(totals()).toContain('120 tokens');
    await Renderer.act(async()=>update({...state,devices:[{...completed,agentUsage:false},{...second,online:false},extra]}));
    expect(tree.root.findAllByProps({testID:'combined-usage'})).toHaveLength(0);
    await press('Tasks');
    expect(titles()).toEqual(['Publish branch']);
    expect(visible()).toContain('Offline');
  } finally {
    await Renderer.act(()=>tree.unmount());
  }
});

test('reconciles sessions while visible and on resume, and stops when remote access changes', async () => {
  jest.useFakeTimers();
  const listen = jest.spyOn(AppState, 'addEventListener');
  const refreshSessions = jest.fn();
  let update!: (next: PhoneState) => void;
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange(state);
    return {
      ready: Promise.resolve(), refreshSessions, close: jest.fn(),
      joinInvitation: jest.fn(), cancelPair: jest.fn(), answer: jest.fn(), chat: jest.fn(), readReport: jest.fn(),
    };
  });
  let tree: Renderer.ReactTestRenderer | undefined;
  const change = (next: AppStateStatus) => Renderer.act(() => {
    for (const [kind, handler] of listen.mock.calls) if (kind === 'change') handler(next);
  });
  try {
    await Renderer.act(async () => {
      tree = Renderer.create(<Workspace userId="account" email="test@example.test" plan="pro" />);
    });
    expect(refreshSessions).toHaveBeenCalledTimes(0);
    await Renderer.act(async () => jest.advanceTimersByTime(60_000));
    expect(refreshSessions).toHaveBeenCalledTimes(1);
    expect(refreshSessions).toHaveBeenNthCalledWith(1, true);
    await change('background');
    await Renderer.act(async () => jest.advanceTimersByTime(180_000));
    expect(refreshSessions).toHaveBeenCalledTimes(1);
    await change('active');
    await change('active');
    expect(refreshSessions).toHaveBeenCalledTimes(2);
    expect(refreshSessions).toHaveBeenNthCalledWith(2, undefined);
    await Renderer.act(async () => update({ ...state, connection: 'off' }));
    await Renderer.act(async () => jest.advanceTimersByTime(180_000));
    expect(refreshSessions).toHaveBeenCalledTimes(2);
  } finally {
    await Renderer.act(() => tree?.unmount());
    listen.mockRestore();
    jest.useRealTimers();
  }
});

test('refreshes an open usage group every three minutes and hides it when reporting is revoked', async () => {
  jest.useFakeTimers();
  const host = { ...state.devices[0], phoneReports: true };
  const readReport = jest.fn().mockResolvedValue({
    kind: 'usage',
    agents: [
      {
        runner: 'codex',
        name: 'Codex',
        usage: { readings: ['1,234 tokens'], limits: [] },
      },
    ],
  });
  let update!: (value: PhoneState) => void;
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange({ ...state, devices: [host] });
    return {
      ready: Promise.resolve(),
      joinInvitation: jest.fn(),
      cancelPair: jest.fn(),
      answer: jest.fn(),
      chat: jest.fn(),
      readReport,
      close: jest.fn(),
    };
  });
  let tree: Renderer.ReactTestRenderer | undefined;
  try {
    await Renderer.act(async () => {
      tree = Renderer.create(
        <Workspace userId="account" email="test@example.test" plan="pro" />,
      );
    });
    const visible = (label: string) =>
      tree!.root
        .findAllByType(Text)
        .some(node => node.props.children === label);
    const button = (label: string) =>
      tree!.root.findAll(
        node =>
          node.props.accessibilityLabel === label &&
          typeof node.props.onPress === 'function',
      )[0];
    expect(button('Tasks').props.accessibilityState.selected).toBe(true);
    await Renderer.act(async () => button('Agents').props.onPress());
    // Usage is read when its list is open.
    const usageReads = () =>
      readReport.mock.calls.filter(([, query]) => query.kind === 'usage')
        .length;
    expect(usageReads()).toBe(0);
    await Renderer.act(async () => button('Agent usage').props.onPress());
    expect(readReport).toHaveBeenLastCalledWith('host', { kind: 'usage' });
    expect(visible('1,234 tokens')).toBe(true);
    await Renderer.act(async () => jest.advanceTimersByTime(60_000));
    expect(usageReads()).toBe(1);
    await Renderer.act(async () => jest.advanceTimersByTime(120_000));
    expect(usageReads()).toBe(2);
    await Renderer.act(async () => button('Tasks').props.onPress());
    await Renderer.act(async () => jest.advanceTimersByTime(180_000));
    expect(usageReads()).toBe(2);
    await Renderer.act(async () =>
      update({ ...state, devices: [{ ...host, phoneReports: false }] }),
    );
    await Renderer.act(async () => button('Agents').props.onPress());
    expect(visible('1,234 tokens')).toBe(false);
    expect(visible('This device isn’t sharing agent usage.')).toBe(true);
  } finally {
    await Renderer.act(() => tree?.unmount());
    jest.useRealTimers();
  }
});

test('shows a sent message at once, keeps it across tabs, and sends the same message again after a missed receipt', async () => {
  const original = state.devices[0];
  const host = {
    ...original,
    phoneReports: true,
    tasks: [{ ...original.tasks[0], canSend: true }],
  };
  let refuse!: (failure: Error) => void;
  const chat = jest
    .fn()
    .mockImplementationOnce(
      () => new Promise((_resolve, reject) => (refuse = reject)),
    )
    .mockResolvedValueOnce('queued');
  const conversation = {
    kind: 'session',
    task: 'session',
    activity: [],
    usage: { readings: [], limits: [] },
  };
  const readReport = jest.fn().mockResolvedValue(conversation);
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    onChange({ ...state, devices: [host] });
    return {
      ready: Promise.resolve(),
      joinInvitation: jest.fn(),
      cancelPair: jest.fn(),
      close: jest.fn(),
      answer: jest.fn(),
      chat,
      readReport,
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(
      <Workspace userId="account" email="test@example.test" plan="pro" />,
    );
  });
  try {
    const press = async (label: string) => {
      const targets = tree.root.findAll(
        node => typeof node.props.onPress === 'function',
      );
      const button =
        targets.find(node => node.props.accessibilityLabel === label) ??
        targets.find(node =>
          node
            .findAllByType(Text)
            .some(child => child.props.children === label),
        );
      expect(button).toBeDefined();
      await Renderer.act(async () => button?.props.onPress());
    };
    const draft = () =>
      tree.root
        .findAllByType(TextInput)
        .find(node => node.props.testID === 'chat-message')!;
    // A message is drawn as its Markdown parts: read them together.
    const said = (words: string) =>
      tree.root
        .findAllByType(Text)
        .filter(node => [node.props.children].flat().join('') === words).length;
    const marked = (label: string) =>
      tree.root
        .findAllByType(View)
        .filter(node => node.props.accessibilityLabel === label).length;
    const shows = (words: string) =>
      tree.root.findAllByType(Text).some(node => node.props.children === words);

    await press('Open Review a release');
    await Renderer.act(async () =>
      draft().props.onChangeText('Check both routes'),
    );
    await press('Inbox');
    await press('Tasks');
    expect(draft().props.value).toBe('Check both routes');

    // Pressed: the message is in the conversation with a clock and the box is empty, while the computer has not
    // answered yet.
    await press('Queue message');
    expect(chat).toHaveBeenCalledTimes(1);
    expect(said('Check both routes')).toBe(1);
    expect(marked('Sending')).toBe(1);
    expect(draft().props.value).toBe('');

    await Renderer.act(async () =>
      refuse(new Error('Could not confirm delivery.')),
    );
    expect(shows('Delivery unconfirmed')).toBe(true);
    expect(shows('Could not confirm delivery.')).toBe(true);
    expect(marked('Sending')).toBe(0);
    expect(said('Check both routes')).toBe(1);

    // It is still there after a look at another tab, and Try again sends the very same message.
    await press('Inbox');
    await press('Tasks');
    expect(shows('Delivery unconfirmed')).toBe(true);
    conversation.activity = [];
    Object.assign(conversation, {
      queue: {
        revision: 'A'.repeat(43),
        canSend: false,
        messages: ['Check both routes'],
      },
    });
    await press('Try again');
    expect(chat).toHaveBeenCalledTimes(2);
    expect(chat.mock.calls[0]).toEqual(chat.mock.calls[1]);
    expect(chat.mock.calls[0]).toEqual([
      'host',
      'session',
      expect.objectContaining({
        what: 'send-message',
        text: 'Check both routes',
      }),
    ]);
    expect(shows('Delivery unconfirmed')).toBe(false);
    // The agent's queue on the computer shows it now: one card, in the queue, and none of its own.
    expect(said('Queued on Work laptop')).toBe(1);
    expect(said('Check both routes')).toBe(1);
    expect(draft().props.value).toBe('');

    chat.mockRejectedValueOnce(new Error('Claude Code did not confirm the reply. Check Terminal before sending it again.'));
    await Renderer.act(async () => draft().props.onChangeText('Review this change'));
    await press('Queue message');
    expect(shows('Delivery unconfirmed')).toBe(true);
    expect(shows('Try again')).toBe(false);
    expect(shows('Dismiss')).toBe(true);
    expect(tree.root.findAllByType(Text).some(node => /computer with access.*Terminal.*Enter/.test(String(node.props.children)))).toBe(true);
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test.each(['already offline', 'disconnects during Send'])('a session that %s keeps the saved reply visible until removal or confirmation', async phase => {
  const original = state.devices[0];
  const task = { ...original.tasks[0], canSend: true };
  const host = { ...original, phoneReports: true, tasks: [task] };
  const offline = { ...state, devices: [{ ...host, online: false, canAct: false, phoneReports: false, tasks: [] }] };
  let update!: (next: PhoneState) => void;
  let savedId!: string;
  const save = (device: string, key: string, reply: PhoneReply) => {
    savedId = reply.id;
    update({ ...offline, queuedReplies: [
      { device, task: key, id: reply.id, text: reply.text, at: 1, state: 'waiting' },
    ] });
  };
  const queueReply = jest.fn(async (device: string, key: string, reply: PhoneReply) => save(device, key, reply));
  const cancelQueuedReply = jest.fn(async () => update(offline));
  const chat = jest.fn(async (device: string, key: string, action: PhoneChatAction) => {
    if (action.what !== 'send-message') throw new Error('Expected a message');
    save(device, key, action);
    return 'waiting' as const;
  });
  const readReport = jest.fn().mockResolvedValueOnce({ kind: 'session', task: task.key, activity: [], usage: { readings: [], limits: [] } })
    .mockImplementation(() => new Promise(() => {}));
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange({ ...state, devices: [host] });
    return {
      ready: Promise.resolve(), joinInvitation: jest.fn(), cancelPair: jest.fn(),
      chat, answer: jest.fn(), close: jest.fn(), readReport,
      canQueueReply: () => true, queueReply, cancelQueuedReply,
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<Workspace userId="account" email="test@example.test" plan="pro" />);
  });
  try {
    await Renderer.act(async () => tree.root.findByType(AgentsView).props.onOpen(host, task));
    if (phase === 'already offline') await Renderer.act(async () => update(offline));
    const draft = () => tree.root.findAllByType(TextInput).find(node => node.props.testID === 'chat-message');
    expect(draft()).toBeDefined();
    expect(tree.root.findAllByProps({ accessibilityLabel: 'Stop task' })).toHaveLength(0);
    await Renderer.act(async () => draft()?.props.onChangeText('Check the stalled build'));
    await Renderer.act(async () => tree.root.findAllByProps({ testID: 'chat-send' })[0].props.onPress());
    const send = phase === 'already offline' ? queueReply : chat;
    expect(send).toHaveBeenCalledWith(host.device, task.key, expect.objectContaining({ text: 'Check the stalled build' }));
    expect(phase === 'already offline' ? chat : queueReply).not.toHaveBeenCalled();
    expect(draft()?.props.value).toBe('');
    expect(tree.root.findAllByType(Text).some(node => node.props.children === 'Queued on this phone')).toBe(true);
    expect(tree.root.findAllByType(Text).filter(node => [node.props.children].flat().join('') === 'Check the stalled build')).toHaveLength(1);
    expect(tree.root.findAllByType(Text).some(node => node.props.children === 'Delivery unconfirmed')).toBe(false);

    if (phase === 'already offline') {
      const remove = tree.root.findAllByProps({ accessibilityLabel: 'Remove queued reply 1' })[0];
      await Renderer.act(async () => remove.props.onPress());
      expect(cancelQueuedReply).toHaveBeenCalledWith(host.device, savedId);
    } else {
      const reads = readReport.mock.calls.length;
      await Renderer.act(async () => update({ ...state, devices: [host], replyConfirmations: [
        { id: savedId, device: host.device, task: task.key, at: 1, delivery: 'sent' },
      ] }));
      expect(readReport.mock.calls.length).toBeGreaterThan(reads);
      expect(tree.root.findAllByType(Text).some(node => node.props.children === 'Queued reply sent to Work laptop.')).toBe(true);
    }
    expect(tree.root.findAllByType(Text).some(node => node.props.children === 'Queued on this phone')).toBe(false);
  } finally { await Renderer.act(() => tree.unmount()); }
});

test('a To-do reply reads only its conversation and keeps it ready for the next visit', async () => {
  jest.useFakeTimers();
  const original = state.devices[0];
  const other = { ...original.tasks[0], key: 'other', title: 'Review an earlier release' };
  const task = { ...original.tasks[0], updatedAt: 100 };
  const host = { ...original, phoneReports: true, tasks: [other, task] };
  let arrive: ((value: unknown) => void) | undefined;
  let update!: (value: PhoneState) => void;
  const conversation = {
    kind: 'session',
    task: 'session',
    activity: [{ kind: 'agent', id: 1, text: 'Both releases build.' }],
    usage: { readings: [], limits: [] },
    history: { session: 's'.repeat(43), recorded: true, cursor: ['a'.repeat(43)] },
  };
  const readReport = jest.fn().mockImplementation((_device, query) =>
    query.task === other.key ? new Promise(() => {}) : Promise.resolve(conversation),
  );
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange({ ...state, devices: [host] });
    return {
      ready: Promise.resolve(),
      joinInvitation: jest.fn(),
      cancelPair: jest.fn(),
      close: jest.fn(),
      answer: jest.fn(),
      chat: jest.fn(),
      readReport,
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  try {
    await Renderer.act(async () => {
      tree = Renderer.create(
        <Workspace userId="account" email="test@example.test" plan="pro" />,
      );
    });
    const press = async (label: string) => {
      const targets = tree.root.findAll(
        node => typeof node.props.onPress === 'function',
      );
      const button =
        targets.find(node => node.props.accessibilityLabel === label) ??
        targets.find(node =>
          node
            .findAllByType(Text)
            .some(child => child.props.children === label),
        );
      expect(button).toBeDefined();
      await Renderer.act(async () => button?.props.onPress());
    };
    const said = (words: string) =>
      tree.root
        .findAllByType(Text)
        .some(node => [node.props.children].flat().join('') === words);
    await press('Tasks');
    await press('Open Review a release');
    expect(readReport).toHaveBeenCalledTimes(1);
    expect(readReport).toHaveBeenLastCalledWith('host', {
      kind: 'session',
      task: 'session',
      view: 'chat',
    });
    expect(said('Both releases build.')).toBe(true);
    await press('Back to Tasks');
    expect(said('Both releases build.')).toBe(false);

    await press('Open Review a release');
    expect(said('Both releases build.')).toBe(true);
    expect(readReport).toHaveBeenCalledTimes(1);
    await press('Back to Tasks');
    await Renderer.act(async () => jest.advanceTimersByTime(1_000));

    // After the cache window, the conversation stays visible while the next read is pending.
    readReport.mockImplementation(
      () => new Promise(resolve => (arrive = resolve)),
    );
    const reads = readReport.mock.calls.length;
    await press('Open Review a release');
    expect(said('Both releases build.')).toBe(true);
    expect(
      tree.root.findAll(
        node => node.props.accessibilityLabel === 'Loading the conversation',
      ),
    ).toHaveLength(0);
    expect(readReport.mock.calls.length).toBe(reads + 1);
    expect(readReport).toHaveBeenLastCalledWith('host', { kind: 'session', task: 'session', view: 'chat' }, conversation);
    await Renderer.act(async () =>
      arrive?.({
        ...conversation,
        activity: [
          ...conversation.activity,
          { kind: 'agent', id: 2, text: 'The notes are written.' },
        ],
        history: { ...conversation.history, cursor: [...conversation.history.cursor, 'b'.repeat(43)] },
      }),
    );
    expect(said('The notes are written.')).toBe(true);

    // A reconnect needs a new read even when the last answer was just received.
    await Renderer.act(async () => update({ ...state, devices: [{ ...host, online: false }] }));
    await Renderer.act(async () => update({ ...state, devices: [host] }));
    expect(readReport).toHaveBeenCalledTimes(reads + 2);
    expect(said('The notes are written.')).toBe(true);
  } finally {
    await Renderer.act(() => tree?.unmount());
    jest.useRealTimers();
  }
});

test.each([
  { age: 100, updatedAt: 100, reads: 1, kind: 'saved' },
  { age: 1_000, updatedAt: 100, reads: 2, kind: 'saved' },
  { age: 100, updatedAt: 101, reads: 2, kind: 'saved' },
  { age: 100, updatedAt: 100, reads: 2, kind: 'live' },
])('opening task revision $updatedAt with a $age ms old $kind preview makes $reads requests', async ({ age, updatedAt, reads, kind }) => {
  const original = state.devices[0];
  const task = { ...original.tasks[0], updatedAt: 100 };
  const host = { ...original, phoneReports: true, tasks: [task] };
  const conversation = {
    kind: 'session' as const,
    task: task.key,
    activity: [{ kind: 'agent' as const, id: 1, text: 'The release is ready.' }],
    usage: { readings: [], limits: [] },
    ...(kind === 'live' ? { livePreview: true as const, history: { session: 's'.repeat(43), recorded: false, cursor: ['a'.repeat(43)] } } : {}),
  };
  let arrive!: (value: typeof conversation) => void;
  const readReport = jest.fn(() => new Promise<typeof conversation>(() => {}))
    .mockImplementationOnce(() => new Promise(resolve => { arrive = resolve; }));
  let update!: (value: PhoneState) => void;
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange({ ...state, devices: [host] });
    return {
      ready: Promise.resolve(), joinInvitation: jest.fn(), cancelPair: jest.fn(),
      close: jest.fn(), answer: jest.fn(), chat: jest.fn(), readReport,
    };
  });
  jest.useFakeTimers();
  let tree: Renderer.ReactTestRenderer | undefined;
  try {
    await Renderer.act(async () => {
      tree = Renderer.create(<Workspace userId="account" email="test@example.test" plan="pro" />);
    });
    const agents = () => tree!.root.findByType(AgentsView).props;
    await Renderer.act(async () => agents().onPeek(host, task));
    await Renderer.act(async () => arrive(conversation));
    await Renderer.act(async () => jest.advanceTimersByTime(age));
    const nextTask = { ...task, updatedAt };
    const nextHost = { ...host, tasks: [nextTask] };
    await Renderer.act(async () => update({ ...state, devices: [nextHost] }));
    await Renderer.act(async () => agents().onOpen(nextHost, nextTask));
    expect(readReport).toHaveBeenCalledTimes(reads);
    expect(tree!.root.findAllByType(Text).some(node => [node.props.children].flat().join('') === 'The release is ready.')).toBe(true);
  } finally {
    await Renderer.act(() => tree?.unmount());
    jest.useRealTimers();
  }
});

test('queued reads follow the open chat through navigation and backgrounding', async () => {
  const original = state.devices[0];
  const tasks = ['first', 'second', 'left', 'open'].map(key => ({ ...original.tasks[0], key, title: key }));
  const host = { ...original, phoneReports: true, tasks };
  saveTasks(host);
  const replies = new Map<string, () => void>();
  const readReport = jest.fn((_device: string, query: PhoneQuery) => new Promise<PhoneReport>(resolve => {
    if (query.kind === 'session') {
      replies.set(query.task, () => resolve({ kind: 'session', task: query.task, activity: [], usage: { readings: [], limits: [] } }));
    }
  }));
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    onChange({ ...state, devices: [host] });
    return {
      ready: Promise.resolve(), joinInvitation: jest.fn(), cancelPair: jest.fn(),
      close: jest.fn(), answer: jest.fn(), chat: jest.fn(), queuesReports: () => true, readReport,
    };
  });
  const initialAppState = AppState.currentState;
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<Workspace userId="account" email="test@example.test" plan="pro" />);
  });
  try {
    const open = (task: (typeof tasks)[number]) => Renderer.act(async () => tree.root.findByType(AgentsView).props.onOpen(host, task));
    const back = () => Renderer.act(async () => tree.root.findByType(SessionView).props.onBack());
    const requested = () => [...replies.keys()];
    for (const task of tasks.slice(0, 3)) {
      await open(task);
      await back();
    }
    await open(tasks[3]);
    expect(requested()).toEqual(['first', 'second']);

    await Renderer.act(async () => replies.get('second')!());
    expect(requested()).toEqual(['first', 'second', 'open']);

    await back();
    await open(tasks[2]);
    const [, appStateChanged] = jest.mocked(AppState.addEventListener).mock.calls.at(-1)!;
    const changeAppState = (next: AppStateStatus) => Renderer.act(async () => {
      AppState.currentState = next;
      appStateChanged(next);
    });
    await changeAppState('background');
    await Renderer.act(async () => replies.get('open')!());
    expect(requested()).toEqual(['first', 'second', 'open']);
    expect(tree.root.findAllByType(Text).some(node => node.props.children === 'Could not load the conversation.')).toBe(false);

    await changeAppState('active');
    expect(requested()).toEqual(['first', 'second', 'open', 'left']);
    expect(readReport).toHaveBeenCalledTimes(4);
  } finally {
    await Renderer.act(() => tree.unmount());
    AppState.currentState = initialAppState;
  }
});

test('what a computer stops sharing is not kept for the next visit', async () => {
  const original = state.devices[0];
  const host = { ...original, phoneReports: true };
  const conversation = {
    kind: 'session',
    task: 'session',
    activity: [{ kind: 'agent', id: 1, text: 'Both releases build.' }],
    usage: { readings: [], limits: [] },
  };
  let finishPrefetch!: (value: typeof conversation) => void;
  const readReport = jest.fn().mockResolvedValue(conversation)
    .mockImplementationOnce(() => new Promise(resolve => { finishPrefetch = resolve; }));
  let update!: (value: PhoneState) => void;
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange({ ...state, devices: [host] });
    return {
      ready: Promise.resolve(),
      joinInvitation: jest.fn(),
      cancelPair: jest.fn(),
      close: jest.fn(),
      answer: jest.fn(),
      chat: jest.fn(),
      readReport,
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(
      <Workspace userId="account" email="test@example.test" plan="pro" />,
    );
  });
  try {
    const press = async (label: string) => {
      const targets = tree.root.findAll(
        node => typeof node.props.onPress === 'function',
      );
      const button =
        targets.find(node => node.props.accessibilityLabel === label) ??
        targets.find(node =>
          node
            .findAllByType(Text)
            .some(child => child.props.children === label),
        );
      expect(button).toBeDefined();
      await Renderer.act(async () => button?.props.onPress());
    };
    const said = (words: string) =>
      tree.root
        .findAllByType(Text)
        .some(node => [node.props.children].flat().join('') === words);
    await Renderer.act(async () => tree.root.findByType(AgentsView).props.onPeek(host, host.tasks[0]));
    await press('Open Review a release');
    // The page joins the read that was started for it. A real computer answers a second read of the same kind,
    // asked while the first is on its way, with nothing: the page then said "Could not load the conversation."
    expect(readReport).toHaveBeenCalledTimes(1);
    expect(said('Both releases build.')).toBe(false);
    expect(said('Could not load the conversation.')).toBe(false);
    await press('Back to Tasks');
    // The computer stops sharing what its sessions say, then shares again, and the next read does not come back.
    await Renderer.act(async () =>
      update({ ...state, devices: [{ ...host, phoneReports: false }] }),
    );
    await Renderer.act(async () => finishPrefetch(conversation));
    readReport.mockImplementation(() => new Promise(() => {}));
    await Renderer.act(async () => update({ ...state, devices: [host] }));
    await press('Open Review a release');
    expect(said('Both releases build.')).toBe(false);
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test.each(['removed', 'ownership withdrawn', 'reports withdrawn'])(
  'a reconnect preserves the draft and a session with access %s discards its old actions',
  async reason => {
  const host = { ...state.devices[0], phoneReports: true };
  const task = host.tasks[0];
  const online = { ...state, devices: [host] };
  let update!: (next: PhoneState) => void;
  let accept!: () => void;
  const answer = jest.fn(() => new Promise<void>(resolve => { accept = resolve; }));
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange(online);
    return {
      ready: Promise.resolve(), joinInvitation: jest.fn(), cancelPair: jest.fn(),
      chat: jest.fn(), answer, close: jest.fn(), readReport: jest.fn(() => new Promise(() => {})),
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => { tree = Renderer.create(<Workspace userId="owner" email="owner@example.test" plan="pro" />); });
  const open = () => tree.root.findByType(AgentsView).props.onOpen(host, task);
  const session = () => tree.root.findByType(SessionView).props;
  try {
    await Renderer.act(async () => open());
    await Renderer.act(async () => session().changeDraft(() => ({ text: 'unfinished' })));
    await Renderer.act(async () => update({ ...state, link: 'connecting', devices: [{ ...host, online: false, tasks: [] }] }));
    expect(session().draft.text).toBe('unfinished');
    expect(session().canReply).toBe(false);
    await Renderer.act(async () => update({ ...state, devices: [{ ...host, tasksPending: true, tasks: [] }] }));
    expect(session().draft.text).toBe('unfinished');
    expect(session().host.online).toBe(true);
    expect(session().canReply).toBe(false);
    await Renderer.act(async () => update(online));
    const old = session();
    await Renderer.act(async () => { old.onReply(0); });
    expect(answer).toHaveBeenCalledTimes(1);
    const restricted = reason === 'reports withdrawn'
      ? { ...host, phoneReports: false }
      : { ...host, tasks: reason === 'removed' ? [] : [{ ...task, mine: false }] };
    await Renderer.act(async () => update({ ...state, devices: [restricted] }));
    expect(tree.root.findAllByType(SessionView)).toHaveLength(0);
    await Renderer.act(async () => update(online));
    await Renderer.act(async () => open());
    await Renderer.act(async () => {
      accept();
      old.changeDraft(() => ({ text: 'old draft' }));
    });
    expect(session().draft.text).toBe('');
    expect(session().answers).toEqual([]);
  } finally { await Renderer.act(() => tree.unmount()); }
});

test('pairs with a scanned or pasted invitation and waits for computer approval', async () => {
  const guest: PhoneState = { standing: 'alone', link: 'off', devices: [] };
  const invitation = `togle-pair:v2:${'A'.repeat(220)}.${'B'.repeat(86)}:${'F'.repeat(64)}`;
  let update!: (value: PhoneState) => void;
  const joinInvitation = jest.fn(async () => {
    update({ ...guest, link: 'guest', invitation: 'waiting' });
  });
  const cancelPair = jest.fn(() => update(guest));
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange(guest);
    return {
      ready: Promise.resolve(),
      joinInvitation,
      cancelPair,
      close: jest.fn(),
      answer: jest.fn(),
      chat: jest.fn(),
      readReport: jest.fn(),
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(
      <Workspace userId="account" email="test@example.test" plan="pro" />,
    );
  });
  const shows = (label: string) =>
    tree.root.findAllByType(Text).some(node => node.props.children === label);
  const press = (title: string) =>
    Renderer.act(async () => {
      const button = tree.root
        .findAll(node => typeof node.props.onPress === 'function' && !node.props.disabled)
        .find(node =>
          node
            .findAllByType(Text)
            .some(child => child.props.children === title),
        );
      expect(button).toBeDefined();
      await button?.props.onPress();
    });
  try {
    expect(shows('Connect this phone')).toBe(true);
    expect(shows('Work laptop')).toBe(false);
    await press('Scan QR code');
    const camera = () => tree.root.findByType(CameraView);
    expect(camera().props.barcodeScannerSettings).toEqual({ barcodeTypes: ['qr'] });
    await Renderer.act(async () => camera().props.onBarcodeScanned({ data: 'https://example.test' }));
    expect(shows('Scan the pairing invitation shown in Togle.')).toBe(true);
    expect(joinInvitation).not.toHaveBeenCalled();
    await Renderer.act(async () => {
      const scan = camera().props.onBarcodeScanned;
      scan({ data: invitation });
      scan({ data: invitation });
    });
    expect(joinInvitation).toHaveBeenCalledTimes(1);
    expect(joinInvitation).toHaveBeenLastCalledWith(invitation);
    expect(shows('Approve this phone on your computer.')).toBe(true);
    expect(shows('Work laptop')).toBe(false);
    await press('Cancel pairing');
    expect(cancelPair).toHaveBeenCalledTimes(1);
    await press('Scan QR code');
    await Renderer.act(async () => camera().props.onMountError({ message: 'Camera unavailable' }));
    expect(
      shows(
        'The camera is unavailable. Paste the invitation to continue.',
      ),
    ).toBe(true);
    await press('Paste invitation');
    const field = () =>
      tree.root
        .findAllByType(TextInput)
        .find(node => node.props.accessibilityLabel === 'Pairing invitation')!;
    expect(field().props.autoFocus).toBe(true);
    expect(shows('Pairing invitation')).toBe(true);
    expect(shows('Scan QR code')).toBe(false);
    await press('Back');
    expect(shows('Scan QR code')).toBe(true);
    await press('Paste invitation');
    await Renderer.act(async () => field().props.onChangeText(invitation));
    joinInvitation.mockRejectedValueOnce(new Error('Could not connect. Try again.'));
    await press('Use invitation');
    expect(shows('Could not connect. Try again.')).toBe(true);
    expect(field().props.value).toBe(invitation);
    await press('Use invitation');
    expect(joinInvitation).toHaveBeenCalledTimes(3);
    expect(joinInvitation).toHaveBeenLastCalledWith(invitation);
    await Renderer.act(async () => update(state));
    expect(shows('Connect this phone')).toBe(false);
    expect(shows('Work laptop')).toBe(true);
  } finally {
    await Renderer.act(() => tree.unmount());
  }
});

test('Open agent preserves the exact terminal and pane across Tasks and Agents, with explicit YOLO confirmation', async () => {
  const stop = jest.fn();
  const watchTerminal = jest.fn(() => stop);
  const chat = jest.fn().mockResolvedValue({});
  const pane = 'pane/' + 'd'.repeat(22);
  let update!: (next: PhoneState) => void;
  jest.mocked(createPhoneClient).mockImplementation(({ onChange }) => {
    update = onChange;
    onChange(withScreen(true));
    return {
      ready: Promise.resolve(), watchTerminal, close: jest.fn(),
      joinInvitation: jest.fn(), cancelPair: jest.fn(), answer: jest.fn(), chat, readReport: jest.fn(),
    };
  });
  const withScreen = (remoteTerminal: boolean, keys: string[] = [], enabled = false): PhoneState => ({
    ...state,
    devices: [{ ...state.devices[0], tasks: [
      { ...state.devices[0].tasks[0], remoteTerminal, ...(remoteTerminal && {
        panes: {token: 'panes-' + keys.length, keys}, yolo: {enabled,token:'yolo-' + enabled},
      }) },
      { ...state.devices[0].tasks[0], key: 'api', title: 'Review API', folder: 'api', pending: [], state: 'working', remoteTerminal },
      { ...state.devices[0].tasks[0], key: 'hidden', title: 'Closed', folder: 'hidden', pending: [], state: 'idle' },
    ] }],
  });
  let tree!: Renderer.ReactTestRenderer;
  const named = (label: string) => tree.root.findAll(node => typeof node.props.onPress === 'function' &&
    (node.props.accessibilityLabel === label || node.findAllByType(Text).some(child => child.props.children === label)));
  const press = (label: string) => Renderer.act(async () => { named(label)[0].props.onPress(); });
  const terminals = () => tree.root.findAll(node => node.props.testID === 'terminal' && typeof node.type === 'string');
  const layOut = () => Renderer.act(async () => {
    tree.root.findAllByType(ScrollView).forEach(node => node.props.horizontal && node.props.onLayout?.({ nativeEvent: { layout: { width: 400 } } }));
  });
  const openTerminal = async () => {
    await press('Open agent');
    expect(named('Back to Agents').length).toBeGreaterThan(0);
    expect(tree.root.findByType(SessionView).props.terminalShown).toBe(true);
    await layOut();
    await Renderer.act(async () => terminals()[0].props.onGrid({ nativeEvent: { cols: terminals()[0].props.cols, rows: 40 } }));
  };

  try {
    await Renderer.act(async () => {
      tree = Renderer.create(<Workspace userId="account" email="test@example.test" plan="pro" />);
    });
    await press('Tasks');
    await press('Open Review a release');
    expect(named('Close the terminal')).toHaveLength(0);
    await openTerminal();
    expect(watchTerminal).toHaveBeenCalledWith('host', 'session', { cols: terminals()[0].props.cols, rows: 40 }, expect.anything());
    // Chat covers the terminal without closing its screen or its subscription.
    const original = terminals()[0];
    await press('Open task');
    expect(stop).not.toHaveBeenCalled();
    expect(terminals()[0]).toBe(original);
    expect(terminals()[0].props.typing).toBe(false);
    expect(named('Close the terminal')).toHaveLength(0);
    expect(named('Back to Tasks').length).toBeGreaterThan(0);

    await openTerminal();
    expect(terminals()[0]).toBe(original);
    expect(watchTerminal).toHaveBeenCalledTimes(1);
    const layoutTab = async () => {
      await layOut();
      expect(terminals()).toHaveLength(1);
      await Renderer.act(async () => terminals()[0].props.onGrid({ nativeEvent: { cols: terminals()[0].props.cols, rows: 40 } }));
    };
    expect(named('Terminal options')).toHaveLength(0);
    expect(named('Close pane')).toHaveLength(0);
    expect(terminals()).toHaveLength(1);
    await press('YOLO mode');
    expect(chat).not.toHaveBeenCalled();
    await press('Enable YOLO');
    expect(chat).toHaveBeenLastCalledWith('host', 'session', { what: 'set-yolo', enabled: true, token: 'yolo-false' });
    await Renderer.act(async () => update(withScreen(true, [], true)));
    expect(named('YOLO mode')[0].props.accessibilityState.checked).toBe(true);
    await press('YOLO mode');
    expect(chat).toHaveBeenLastCalledWith('host', 'session', { what: 'set-yolo', enabled: false, token: 'yolo-true' });
    await press('Add terminal');
    expect(chat).toHaveBeenLastCalledWith('host', 'session', { what: 'change-pane', token: 'panes-0' });
    await Renderer.act(async () => update(withScreen(true, [pane])));
    await layoutTab();
    expect(watchTerminal).toHaveBeenLastCalledWith('host', 'session', expect.anything(), expect.anything(), pane);
    expect(named('Codex · Review API · api')).toHaveLength(0);
    await Renderer.act(async () => named('Codex · website').find(node => node.props.accessibilityRole === 'tab')!.props.onPress());
    await layoutTab();
    expect(watchTerminal).toHaveBeenLastCalledWith('host', 'session', expect.anything(), expect.anything());
    expect(named('Close pane')).toHaveLength(0);
    await press('Terminal 2');
    await layoutTab();
    const shellView = terminals()[0];
    const opens = watchTerminal.mock.calls.length;
    await press('Open task');
    await openTerminal();
    expect(terminals()[0]).toBe(shellView);
    expect(watchTerminal).toHaveBeenCalledTimes(opens);
    expect(watchTerminal).toHaveBeenLastCalledWith('host', 'session', expect.anything(), expect.anything(), pane);
    const messages = chat.mock.calls.length;
    // A shell exiting on either device returns to the attached agent, without a second close.
    await Renderer.act(async () => update(withScreen(true)));
    await layoutTab();
    expect(named('Terminal 2')).toHaveLength(0);
    expect(named('Close pane')).toHaveLength(0);
    expect(watchTerminal).toHaveBeenLastCalledWith('host', 'session', expect.anything(), expect.anything());
    expect(chat).toHaveBeenCalledTimes(messages);
    await press('Add terminal');
    await Renderer.act(async () => update(withScreen(true, [pane])));
    await layoutTab();
    await press('Close pane');
    expect(chat).toHaveBeenLastCalledWith('host', 'session', { what: 'change-pane', token: 'panes-1', close: pane });
    await Renderer.act(async () => update(withScreen(true)));
    await layoutTab();
    expect(watchTerminal).toHaveBeenLastCalledWith('host', 'session', expect.anything(), expect.anything());
    await Renderer.act(async () => update(withScreen(false)));
    expect(terminals()).toHaveLength(0);
    expect(named('Back to Agents').length).toBeGreaterThan(0);
    expect(tree.root.findAllByType(Text).some(node => String(node.props.children).includes('Settings → Devices'))).toBe(true);
    await press('Open task');
    mockShowsTerminals = false;
    await Renderer.act(async () => update(withScreen(true)));
    await press('Open agent');
    expect(terminals()).toHaveLength(0);
    expect(tree.root.findAllByType(Text).some(node => String(node.props.children).includes('Update Togle'))).toBe(true);
  } finally {
    mockShowsTerminals = true;
    await Renderer.act(() => tree.unmount());
  }
});
