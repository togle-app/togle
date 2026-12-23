import React from 'react';
import {
  Animated,
  Dimensions,
  Image,
  Keyboard,
  Linking,
  ScrollView,
  StyleSheet,
  Text,
  View,
} from 'react-native';
import Renderer from 'react-test-renderer';
import type { ChatFollowEvent } from '../../src/shared/phone-report';
import { REQUEST_TIME_ERROR } from '../../src/shared/reach-time';
import type { Answer } from '../src/ChatThread';
import { config } from '../src/config.generated';
import { ChatDock, type ChatDraft } from '../src/ChatDock';
import type { Device, Request, Task } from '../src/device-client';
import { Spin } from '../src/motion';
import type { PhoneQuery, PhoneSessionReport } from '../src/phone-report';
import { keepReport, reportKey, type KeptReports } from '../src/ReportUsage';
import { Session } from '../src/Session';
import { Button } from '../src/ui';

test('a live reply appears after the saved page without mixing the two cursors', () => {
  const kept: KeptReports = new Map();
  const key = reportKey('host', 'task');
  const saved: PhoneSessionReport = {
    kind: 'session', task: 'task', usage: { readings: [], limits: [] },
    activity: [{ kind: 'you', text: 'Status?', id: 1, at: 1000 }, { kind: 'agent', text: 'Running', at: 1100, id: 2 }],
    history: { session: 's'.repeat(43), recorded: true, earlier: 'b'.repeat(43), cursor: ['a'.repeat(43), 'b'.repeat(43)] },
  };
  const live: PhoneSessionReport = { ...saved,
    activity: [{ kind: 'agent', text: 'Passed', id: 1, at: 1200 }],
    history: { session: saved.history!.session, recorded: false, cursor: ['c'.repeat(43)] },
  };
  const show = (value: PhoneSessionReport) => keepReport(kept, key, value) as PhoneSessionReport;
  const texts = (value: PhoneSessionReport) => show(value).activity.map(entry => entry.text);
  show(saved);
  const view = show(live);
  expect(view.activity.map(row => row.text)).toEqual(['Status?', 'Running', 'Passed']);
  expect(view.history?.earlier).toBe(saved.history?.earlier);
  expect(view.history?.cursor).toBeUndefined();
  expect(kept.get(key)?.report).toBe(live);
  const next: PhoneSessionReport = { ...live, activity: [{ ...live.activity[0], text: 'Passed both.' }] };
  expect(texts(next)).toEqual(['Status?', 'Running', 'Passed both.']);
  expect(texts({ ...live, activity: [], model: 'Updated model', history: { ...live.history!, cursor: [] } }))
    .toEqual(['Status?', 'Running', 'Passed both.']);
  expect(kept.get(key)?.report).toEqual({ ...next, model: 'Updated model' });
  // A successful read of the file can still end at the old boundary for one more refresh.
  expect(texts(saved)).toEqual(['Status?', 'Running', 'Passed both.']);
  expect(kept.get(key)?.report).toBe(saved);
  expect(texts({ ...saved, activity: [...saved.activity, { ...next.activity[0], id: 3 }] }))
    .toEqual(['Status?', 'Running', 'Passed both.']);
  expect(texts({ ...live, activity: [{ ...live.activity[0], at: 1300, text: 'Out of order' }, ...live.activity] }))
    .toEqual(['Status?', 'Running', 'Passed both.']);
  expect(texts({ ...live, history: { ...live.history!, session: 'q'.repeat(43) } })).toEqual(['Passed']);
});

test('a remote setup problem names the host and keeps the original request in Chat', async () => {
  const task: Task = {
    key: 'hermes:nightly',
    title: 'Nightly report',
    agent: 'Hermes',
    state: 'failed',
    setup: 'model-provider',
    folder: 'reports',
    line: '',
    mine: true,
    pending: [],
  };
  const host: Device = {
    device: 'desktop',
    name: 'Build server',
    role: 'server',
    online: true,
    canAct: true,
    phoneReports: true,
    tasks: [task],
  };
  const loadReport = jest.fn().mockResolvedValue({
    kind: 'session',
    task: task.key,
    activity: [{ kind: 'you', text: 'Write the report', delivery: 'sent' }],
    usage: { readings: [], limits: [] },
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<Session host={host} task={task} title={task.title}
      agent={task.agent} request={undefined} answers={[]} active canReply={false} loadReport={loadReport}
      onBack={jest.fn()} onReply={jest.fn()} />);
  });
  try {
    const text = tree.root.findAllByType(Text).map(node => node.props.children).flat(Infinity);
    expect(text).toEqual(expect.arrayContaining([
      'Setup needed',
      'Run hermes model on Build server to connect a model provider, then send your request again.',
      'Write the report',
    ]));
  } finally {
    await Renderer.act(async () => tree.unmount());
  }
});

test('an open Android Chat displays pushed rows and releases its feed when hidden', async () => {
  const task: Task = { key: 'active', title: 'Review', agent: 'Codex', state: 'working', folder: 'work', line: '', mine: true, pending: [] };
  const host: Device = { device: 'desktop', name: 'Work PC', role: 'computer', online: true, canAct: true,
    phoneReports: true, chatFollow: true, tasks: [task] };
  const stop = jest.fn();
  let publish!: (event: ChatFollowEvent) => void;
  const loadReport = Object.assign(jest.fn(), {
    follow: jest.fn((_device, _task, _recent, update: (event: ChatFollowEvent) => void) => { publish = update; return stop; }),
  });
  const render = (active: boolean, revision: number) => <Session host={host} task={{ ...task, updatedAt: revision }} title={task.title}
    agent={task.agent} request={undefined} answers={[]} active={active} canReply={false} loadReport={loadReport}
    onBack={jest.fn()} onReply={jest.fn()} />;
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => { tree = Renderer.create(render(true, 1)); });
  try {
    const pushed: PhoneSessionReport = { kind: 'session', task: task.key,
      activity: [{ kind: 'agent', text: 'Delivered live' }], usage: { readings: [], limits: [] } };
    await Renderer.act(async () => publish({ report: pushed }));
    await Renderer.act(async () => tree.update(render(true, 2)));
    expect(tree.root.findAllByType(Text).map(node => node.props.children).flat(Infinity)).toContain('Delivered live');
    expect(loadReport).not.toHaveBeenCalled();
    expect(loadReport.follow).toHaveBeenCalledTimes(1);
    await Renderer.act(async () => tree.update(render(false, 3)));
    expect(stop).toHaveBeenCalledTimes(1);
  } finally {
    await Renderer.act(async () => tree.unmount());
  }
});

test('a phone shows the latest live update separately, then one final answer', async () => {
  const task: Task = { key: 'review', title: 'Review', agent: 'Codex', state: 'working', folder: 'work', line: '', mine: true, pending: [] };
  const host: Device = { device: 'desktop', name: 'Work PC', role: 'computer', online: true, canAct: true,
    phoneReports: true, chatFollow: true, tasks: [task] };
  let publish!: (event: ChatFollowEvent) => void;
  const loadReport = Object.assign(jest.fn(), {
    follow: jest.fn((_device, _task, _recent, update: (event: ChatFollowEvent) => void) => { publish = update; return jest.fn(); }),
  });
  const render = (next: Task) => <Session host={host} task={next} title={task.title} agent={task.agent}
    request={undefined} answers={[]} active canReply={false} loadReport={loadReport} onBack={jest.fn()} onReply={jest.fn()} />;
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => { tree = Renderer.create(render(task)); });
  try {
    const report: PhoneSessionReport = { kind: 'session', task: task.key,
      activity: [{ kind: 'you', text: 'Review' }], usage: { readings: [], limits: [] } };
    const text = () => tree.root.findAllByType(Text).flatMap(node => [node.props.children].flat(Infinity));
    const count = (id: string) => tree.root.findAllByType(View).filter(node => node.props.testID === id).length;
    for (const progress of ['Reading the notes', 'Checking the links']) {
      await Renderer.act(async () => publish({ report: { ...report, progress } }));
      expect(text()).toContain(progress);
      expect(count('agent-progress')).toBe(1);
      expect(count('chat-agent')).toBe(0);
    }
    expect(text()).not.toContain('Reading the notes');
    await Renderer.act(async () => tree.update(render({ ...task, turnOver: true })));
    expect(count('agent-progress')).toBe(0);
    await Renderer.act(async () => tree.update(render(task)));
    await Renderer.act(async () => publish({ report: {
      ...report, activity: [...report.activity, { kind: 'agent', text: 'All links work.' }],
    } }));
    expect(count('agent-progress')).toBe(0);
    expect(count('chat-agent')).toBe(1);
    expect(text()).not.toContain('Checking the links');
  } finally { await Renderer.act(async () => tree.unmount()); }
});

test('Android Chat loads earlier pages on demand while live messages keep arriving', async () => {
  const task: Task = { key: 'review', title: 'Review', agent: 'Codex', state: 'working', folder: 'work', line: '', mine: true, pending: [] };
  const host: Device = { device: 'desktop', name: 'Work PC', role: 'computer', online: true, canAct: true,
    phoneReports: true, chatFollow: true, tasks: [task] };
  const session = 's'.repeat(43);
  const before = 'b'.repeat(43);
  const oldest = 'a'.repeat(43);
  const row = (id: number) => ({ kind: 'agent' as const, id, text: `Message ${id}` });
  const report = (ids: number[], history: NonNullable<PhoneSessionReport['history']>): PhoneSessionReport => ({
    kind: 'session', task: task.key, usage: { readings: [], limits: [] }, activity: ids.map(row), history,
  });
  let publish!: (event: ChatFollowEvent) => void;
  let finish!: (value: PhoneSessionReport) => void;
  const kept: KeptReports = new Map();
  const loadReport = Object.assign(jest.fn((_device: string, _query: PhoneQuery) => new Promise<PhoneSessionReport>(resolve => { finish = resolve; })), {
    follow: jest.fn((_device, _task, _recent, update: (event: ChatFollowEvent) => void) => { publish = update; return jest.fn(); }),
  });
  let tree!: Renderer.ReactTestRenderer;
  const renderedMessages = () => tree.root.findAllByType(Text).flatMap(node => [node.props.children].flat(Infinity))
    .filter(text => typeof text === 'string' && /^Message \d+$/.test(text));
  const button = () => tree.root.findAllByProps({ testID: 'chat-show-earlier' })[0];
  try {
    await Renderer.act(async () => {
      tree = Renderer.create(<Session host={host} task={task} title={task.title} agent={task.agent} request={undefined}
        answers={[]} active canReply={false} loadReport={loadReport} kept={kept} onBack={jest.fn()} onReply={jest.fn()} />);
    });
    const recent = report([3, 4], { session, recorded: true, earlier: before, cursor: ['c'.repeat(43), 'd'.repeat(43)] });
    const prompts = () => tree.root.findAllByType(View).filter(node => node.props.testID === 'chat-prompt')
      .flatMap(node => node.findAllByType(Text).map(item => item.props.children)).flat(Infinity)
      .filter(text => typeof text === 'string' && text.startsWith('Review this'));
    recent.prompt = { text: 'Review this…', delivery: 'delivered' };
    await Renderer.act(async () => publish({ report: recent }));
    expect(prompts()).toEqual(['Review this…']);
    expect(renderedMessages()).toEqual(['Message 3', 'Message 4']);
    expect(loadReport).not.toHaveBeenCalled();

    await Renderer.act(async () => {
      button().props.onPress();
      button().props.onPress();
    });
    expect(button().props.disabled).toBe(true);
    expect(loadReport).toHaveBeenCalledTimes(1);
    expect(loadReport).toHaveBeenCalledWith(host.device, { kind: 'session', view: 'chat', task: task.key,
      older: { session, recorded: true, before } });

    const updated = report([4, 5], { session, recorded: true, earlier: 'c'.repeat(43), cursor: ['d'.repeat(43), 'e'.repeat(43)] });
    updated.prompt = recent.prompt;
    await Renderer.act(async () => publish({ report: updated }));
    expect(prompts()).toEqual(['Review this…']);
    expect(renderedMessages()).toEqual(['Message 3', 'Message 4', 'Message 5']);
    const previous = report([2], { session, recorded: true, before, earlier: oldest });
    previous.activity.unshift({ kind: 'you', text: 'Review this change', delivery: 'delivered' });
    await Renderer.act(async () => finish(previous));
    expect(prompts()).toEqual(['Review this change']);
    expect(renderedMessages()).toEqual(['Message 2', 'Message 3', 'Message 4', 'Message 5']);
    expect(kept.get(reportKey(host.device, task.key))?.report).toBe(updated);

    const latest = report([5, 6], { session, recorded: true, earlier: 'd'.repeat(43), cursor: ['e'.repeat(43), 'f'.repeat(43)] });
    await Renderer.act(async () => publish({ report: latest }));
    expect(renderedMessages()).toEqual(['Message 2', 'Message 3', 'Message 4', 'Message 5', 'Message 6']);
    const preview = report([7], { session, recorded: false, cursor: ['g'.repeat(43)] });
    await Renderer.act(async () => publish({ report: preview }));
    expect(renderedMessages()).toEqual(['Message 2', 'Message 3', 'Message 4', 'Message 5', 'Message 6']);
    await Renderer.act(async () => button().props.onPress());
    expect(loadReport).toHaveBeenLastCalledWith(host.device, { kind: 'session', view: 'chat', task: task.key,
      older: { session, recorded: true, before: oldest } });
    await Renderer.act(async () => finish(report([1], { session, recorded: true, before: oldest })));
    expect(renderedMessages()).toEqual(['Message 1', 'Message 2', 'Message 3', 'Message 4', 'Message 5', 'Message 6']);
    expect(button()).toBeUndefined();
  } finally {
    await Renderer.act(async () => tree?.unmount());
  }
});

test('keeps the model in details and leaves a phone answer in conversation order', async () => {
  const task: Task = {
    key: 's',
    title: 'Review the layout',
    agent: 'Codex',
    state: 'waiting',
    folder: 'website',
    line: '',
    mine: true,
    pending: [],
  };
  const host: Device = {
    device: 'desktop',
    name: 'Work PC',
    role: 'computer',
    online: true,
    canAct: true,
    phoneReports: true,
    tasks: [task],
  };
  const request: Request = {
    id: 'q',
    kind: 'question',
    question: 'Which theme?',
    choices: ['Green', 'Blue'],
  };
  const at = Date.now();
  const report: PhoneSessionReport = {
    kind: 'session',
    task: 's',
    model: 'Fast',
    usage: { readings: ['600 tokens'], limits: [] },
    activity: [
      {
        kind: 'you',
        id: 1,
        at,
        text: 'Review both layouts.',
        delivery: 'delivered',
      },
      { kind: 'work', id: 2, at, text: '1 step: ran 1 command' },
      {
        kind: 'agent',
        id: 3,
        at,
        text: '**Both layouts pass.**\n\n```js\ntheme = "system";\n```',
      },
    ],
  };
  const loadReport = jest.fn().mockResolvedValue(report);
  const reply = jest.fn();
  const render = (next: Task, pending?: Request, answers: Answer[] = []) => (
    <Session
      host={host}
      task={next}
      title={task.title}
      agent={task.agent}
      request={pending}
      answers={answers}
      canReply
      active
      loadReport={loadReport}
      onBack={jest.fn()}
      onReply={reply}
    />
  );
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(render(task, request));
  });
  const messages = () =>
    tree.root
      .findAllByType(View)
      .map(node => node.props.testID)
      .filter(id => id?.startsWith('chat-'));
  const receipts = (label: string) =>
    tree.root
      .findAllByType(View)
      .filter(node => node.props.accessibilityLabel === label);
  expect(messages()).toEqual([
    'chat-prompt',
    'chat-work',
    'chat-agent',
    'chat-question',
  ]);
  const words = () => tree.root.findAllByType(Text).map(node => node.props.children);
  expect(words()).toContain('Open agent');
  expect(words()).not.toContain('Fast');
  await Renderer.act(async () => tree.root.findAll(node =>
    node.props.accessibilityLabel === 'Session details' && typeof node.props.onPress === 'function')[0].props.onPress());
  expect(words().flat()).toEqual(expect.arrayContaining(['Codex', 'Fast']));
  await Renderer.act(async () => tree.root.findAll(node =>
    node.props.title === 'Done' && typeof node.props.onPress === 'function')[0].props.onPress());
  expect(loadReport).toHaveBeenLastCalledWith('desktop', {
    kind: 'session',
    task: 's',
    view: 'chat',
  });
  const option = tree.root.findAll(
    node =>
      node.props.testID === 'answer-choice-0' &&
      typeof node.props.onPress === 'function',
  )[0];
  await Renderer.act(async () => option.props.onPress());
  expect(reply).toHaveBeenCalledWith(0, '["agent",3]');
  const answer: Answer = {
    request: 'q',
    question: 'Which theme?',
    choice: 'Green',
    after: reply.mock.calls[0][1],
    phase: 'sent',
    at: at + 1,
  };
  loadReport.mockResolvedValue({
    ...report,
    activity: [
      ...report.activity,
      { kind: 'agent', id: 4, at: at + 2, text: 'Green it is.' },
    ],
  });
  await Renderer.act(async () =>
    tree.update(render({ ...task, state: 'idle' }, undefined, [answer])),
  );
  expect(messages()).toEqual([
    'chat-prompt',
    'chat-work',
    'chat-agent',
    'chat-prompt',
    'chat-agent',
  ]);
  expect(receipts('Sent to host')).toHaveLength(1);
  expect(receipts('Delivered to agent')).toHaveLength(1);
  loadReport.mockResolvedValue({
    ...report,
    activity: [
      ...report.activity,
      {
        kind: 'you',
        id: 4,
        at: at + 1,
        replyTo: 'q',
        delivery: 'delivered',
        text: 'Replying to “Which theme?”: Green',
      },
      { kind: 'agent', id: 5, at: at + 2, text: 'Green it is.' },
    ],
  });
  await Renderer.act(async () =>
    tree.update(render({ ...task, state: 'working' }, undefined, [answer])),
  );
  expect(messages()).toEqual([
    'chat-prompt',
    'chat-work',
    'chat-agent',
    'chat-prompt',
    'chat-agent',
  ]);
  expect(receipts('Sent to host')).toHaveLength(0);
  expect(receipts('Delivered to agent')).toHaveLength(2);
  await Renderer.act(() => tree.unmount());
});

describe('a session this phone cannot answer or write to', () => {
  const task: Task = {
    key: 's',
    title: 'Choose a report format',
    agent: 'Hermes',
    state: 'waiting',
    folder: 'release',
    line: '',
    mine: true,
    pending: [],
  };
  const host: Device = {
    device: 'server',
    name: 'Build server',
    role: 'computer',
    online: true,
    canAct: true,
    phoneReports: true,
    tasks: [task],
  };
  const report: PhoneSessionReport = {
    kind: 'session',
    task: 's',
    usage: { readings: [], limits: [] },
    activity: [{ kind: 'you', id: 1, text: 'Prepare the release report.' }],
  };
  async function open(
    props: Partial<React.ComponentProps<typeof Session>> = {},
  ) {
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(
        <Session
          host={host}
          task={task}
          title={task.title}
          agent={task.agent}
          request={undefined}
          answers={[]}
          canReply
          active
          loadReport={jest.fn().mockResolvedValue(report)}
          onBack={jest.fn()}
          onReply={jest.fn()}
          {...props}
        />,
      );
    });
    const words = () =>
      tree.root.findAllByType(Text).map(node => node.props.children);
    const labelled = (label: string) =>
      tree.root.findAll(
        node =>
          node.props.accessibilityLabel === label &&
          typeof node.props.onPress === 'function',
      );
    return { tree, words, labelled };
  }

  test('a free-text Codex question keeps its wording and status when no mobile choices were shared', async () => {
    const question = 'Which build should I compare?';
    const { tree, words } = await open({
      task: {...task, agent:'Codex', pending:[{id:'q',kind:'question',question}]},
      agent:'Codex', onTerminal:jest.fn(),
    });
    expect(words()).toContain(question);
    expect(words()).toContain('Question for you');
    expect(words()).toContain('Codex needs an answer in Terminal.');
    expect(tree.root.findAll(node => node.props.testID?.startsWith('answer-choice-'))).toHaveLength(0);
    expect(tree.root.findAllByType(Button).some(node => node.props.testID === 'answer-in-terminal')).toBe(true);
    await Renderer.act(() => tree.unmount());
  });

  test('says on which computer to continue when the agent waits for something the phone was not given', async () => {
    const { tree, words, labelled } = await open();
    expect(words()).toContain('Continue on Build server');
    expect(words()).toContain('Hermes is waiting for an answer there.');
    // The card says where to go: no second line under it, and nothing to stop while the computer takes no messages.
    expect(words()).not.toContain('Reply on Build server');
    expect(words()).not.toContain('Stop task');
    expect(labelled('Stop task')).toHaveLength(0);
    await Renderer.act(() => tree.unmount());
  });

  test('offers Stop task once, in the card, when the computer takes it from this phone', async () => {
    const chat = jest.fn().mockResolvedValue(undefined);
    const { tree, words, labelled } = await open({
      task: { ...task, canSend: true, canStop: true },
      onChat: chat,
      changeDraft: jest.fn(),
    });
    expect(words()).toContain('Continue on Build server');
    expect(labelled('Stop task')).toHaveLength(0);
    const stop = tree.root
      .findAll(node => typeof node.props.onPress === 'function')
      .find(node =>
        node
          .findAllByType(Text)
          .some(child => child.props.children === 'Stop task'),
      );
    expect(stop).toBeDefined();
    await Renderer.act(async () => stop?.props.onPress());
    expect(chat).toHaveBeenCalledTimes(1);
    expect(chat).toHaveBeenCalledWith({ what: 'stop' });
    await Renderer.act(() => tree.unmount());
  });

  test('a waiting session without a reason can be answered in Terminal with YOLO on', async () => {
    const terminal = jest.fn();
    const changeDraft = jest.fn();
    const {tree, words} = await open({
      task:{...task, remoteTerminal:true, canSend:true, canStop:true, yolo:{enabled:true}},
      onChat:jest.fn(), onTerminal:terminal, changeDraft,
    });
    expect(words()).toContain('YOLO on');
    expect(words()).toContain('Hermes needs your input in Terminal. YOLO can’t answer this prompt.');
    expect(tree.root.findAllByType(ChatDock)).toHaveLength(0);
    const button = tree.root.findAllByType(Button).find(node=>node.props.testID === 'answer-in-terminal');
    await Renderer.act(async () => { button!.props.onPress(); });
    expect(terminal).toHaveBeenCalledTimes(1);
    expect(changeDraft).not.toHaveBeenCalled();
    await Renderer.act(() => tree.unmount());
  });

  test('opening an app on the phone never answers on the paired computer until confirmed',async () => {
    const browser = jest.spyOn(Linking, 'openURL').mockResolvedValue(undefined);
    const onReply = jest.fn();
    const request:Request = {id:'approval-1',kind:'question',appSignIn:'https://chatgpt.com/apps/notion/asdk_app_'+'a'.repeat(32),
      question:'Sign in to Notion on ChatGPT to use it in Codex.',choices:['I’ve signed in','Skip']};
    const { tree, words } = await open({task:{...task,agent:'Codex',pending:[request],canSend:true,yolo:{enabled:true}},
      request,onChat:jest.fn(),changeDraft:jest.fn(),onReply});
    try {
      const button = (id:string) => tree.root.findAllByType(Button).find(node=>node.props.testID === id);
      expect(tree.root.findAllByType(ChatDock)).toHaveLength(0);
      expect(browser).not.toHaveBeenCalled();
      expect(words()).toContain('Codex needs Notion. YOLO can’t sign you in. Use this session’s account on chatgpt.com.');
      expect(button('app-sign-in-continue')).toBeUndefined();
      browser.mockRejectedValueOnce(new Error('No browser available'));
      await Renderer.act(async () => {button('open-app-sign-in')!.props.onPress();});
      expect(words().flat(Infinity)).toContain(request.appSignIn);
      expect(onReply).not.toHaveBeenCalled();
      await Renderer.act(async () => {button('open-app-sign-in')!.props.onPress();});
      expect(words().flat(Infinity)).not.toContain(request.appSignIn);
      expect(browser).toHaveBeenCalledWith(request.appSignIn);
      expect(onReply).not.toHaveBeenCalled();
      await Renderer.act(async () => {button('app-sign-in-continue')!.props.onPress();});
      expect(onReply.mock.calls[0][0]).toBe(0);
    } finally {
      browser.mockRestore();
      await Renderer.act(() => tree.unmount());
    }
  });

  test('keeps Stop beside the message box while the agent works', async () => {
    const { tree, words, labelled } = await open({
      task: { ...task, state: 'working', canSend: true, canStop: true },
      onChat: jest.fn(),
      changeDraft: jest.fn(),
    });
    expect(words()).not.toContain('Continue on Build server');
    expect(labelled('Stop task')).toHaveLength(1);
    await Renderer.act(() => tree.unmount());
  });

  test('names the computer where replies are allowed when they are off for this phone', async () => {
    const working: Task = { ...task, state: 'working' };
    const off = await open({ task: working, canReply: false });
    expect(off.words()).toContain('Phone replies are off');
    expect(off.words()).toContain(
      'On Build server, open Togle → Settings → Devices and turn on Allow control for this phone.',
    );
    await Renderer.act(() => off.tree.unmount());

    const on = await open({ task: working });
    expect(on.words()).toContain('Reply on Build server');
    expect(on.words()).not.toContain('Phone replies are off');
    await Renderer.act(() => on.tree.unmount());
  });

  test.each<Device['role']>(['computer', 'server'])('continue uses a saved session offer from a %s and waits for it to open', async role => {
    const token = 'c'.repeat(43);
    const saved: Task = { ...task, mine: false, state: 'idle', canRead: true, handoff: { kind: 'saved', token } };
    let finish!: () => void;
    const chat = jest.fn(() => new Promise<undefined>(resolve => { finish = () => resolve(undefined); }));
    const { tree, words } = await open({ host: { ...host, role, tasks: [saved] }, task: saved, onChat: chat });
    try {
      const button = tree.root.findAllByType(Button).find(item => item.props.title === 'Continue session');
      expect(button).toBeDefined();
      await Renderer.act(async () => { button!.props.onPress(); });
      expect(chat).toHaveBeenCalledWith({ what: 'take-over', token });
      expect(words()).toContain('Opening…');
      expect(tree.root.findAllByType(Button).find(item => item.props.title === 'Opening…')?.props.disabled).toBe(true);
      await Renderer.act(async () => { finish(); });
      expect(chat).toHaveBeenCalledTimes(1);
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test.each([true, false])('keeps an active conversation read-only with stale offer %s', async stale => {
    const activeTask: Task = { ...task, mine: false, state: 'working', canRead: true,
      handoff: stale ? { kind: 'saved', token: 'a'.repeat(43) } : undefined };
    const { tree, words } = await open({ task: activeTask, onChat: jest.fn() });
    try {
      expect(words()).toContain('Read-only conversation');
      expect(words()).toContain('This session is still open on Build server. Reply there.');
      expect(tree.root.findAllByType(Button).some(item => item.props.title === 'Continue session')).toBe(false);
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test('says that nothing can be sent while the computer is offline', async () => {
    const { tree, words } = await open({
      host: { ...host, online: false, canAct: false, tasks: [] },
      task: undefined,
      canReply: false,
    });
    expect(words()).toContain('Build server is offline.');
    expect(words()).toContain('Sending unavailable');
    expect(words()).not.toContain('Phone replies are off');
    await Renderer.act(() => tree.unmount());
  });

  test.each<Device['role']>(['computer', 'server'])('shows how to add Chat to task-only access for a %s session', async role => {
    const working: Task = { ...task, state: 'working' };
    const { tree, words } = await open({
      host: { ...host, role, phoneAccessViaManager: 'control', phoneManager: { device: 'owner', name: 'Work laptop' }, tasks: [working] },
      task: working,
      canReply: false,
    });
    try {
      expect(words()).toContain('Phone replies are off');
      expect(words()).toContain('On Work laptop, open Settings → Devices. Under this phone, select Build server and turn Allow control off and back on to include Chat.');
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test.each([
    ['dev', 'togle-dev'],
    ['beta', 'togle-beta'],
    ['production', 'togle'],
  ])('server permission help names the %s command', async (channel, command) => {
    const setting = jest.replaceProperty(config, 'channel', channel);
    const working: Task = { ...task, state: 'working' };
    const { tree, words } = await open({
      host: { ...host, role: 'server', canAct: false, phoneAccessViaManager: undefined, tasks: [working] },
      task: working,
      canReply: false,
    });
    try {
      expect(words()).toContainEqual(expect.stringContaining('with ' + command + ' setup.'));
    } finally {
      setting.restore();
      await Renderer.act(() => tree.unmount());
    }
  });

  test('gives the path to the right server and switch on the managing computer', async () => {
    const working: Task = { ...task, state: 'working' };
    const { tree, words } = await open({
      host: { ...host, role: 'server', phoneAccessViaManager: 'view', tasks: [working] },
      task: working,
      canReply: false,
    });
    try {
      expect(words()).toContain('On the managing computer, open Settings → Devices. Under this phone, select Build server and turn on Allow control.');
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test('does not tell someone to select the managing computer as a remote host on itself', async () => {
    const working: Task = { ...task, state: 'working' };
    const { tree, words } = await open({
      host: { ...host, role: 'computer', phoneAccessViaManager: 'view', phoneManager: { device: host.device, name: host.name }, tasks: [working] },
      task: working,
      canReply: false,
    });
    try {
      expect(words()).toContain('On Build server, open Togle → Settings → Devices and turn on Allow control for this phone.');
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test('keeps the device permission instructions for a phone that previously held Chat access', async () => {
    const working: Task = { ...task, state: 'working' };
    const { tree, words } = await open({
      host: { ...host, role: 'computer', canAct: false, phoneAccessViaManager: 'chat', tasks: [working] },
      task: working,
      canReply: false,
    });
    try {
      expect(words()).toContain('Phone replies are off');
      expect(words()).toContain('On Build server, open Togle → Settings → Devices and turn on Allow control for this phone.');
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });
});

describe('reading a conversation', () => {
  const task: Task = {
    key: 's',
    title: 'Check the release build',
    agent: 'Codex',
    state: 'working',
    folder: 'release',
    line: '',
    mine: true,
    pending: [],
  };
  const host: Device = {
    device: 'server',
    name: 'Build server',
    role: 'computer',
    online: true,
    canAct: true,
    phoneReports: true,
    tasks: [task],
  };
  const report: PhoneSessionReport = {
    kind: 'session',
    task: 's',
    usage: { readings: [], limits: [] },
    activity: [{ kind: 'agent', id: 1, text: 'The build finished.' }],
  };
  const element = (
    load: jest.Mock,
    props: Partial<React.ComponentProps<typeof Session>> = {},
  ) => (
    <Session
      host={host}
      task={task}
      sessionKey="s"
      title={task.title}
      agent={task.agent}
      request={undefined}
      answers={[]}
      canReply
      active
      loadReport={load}
      onBack={jest.fn()}
      onReply={jest.fn()}
      {...props}
    />
  );
  const wordsOf = (tree: Renderer.ReactTestRenderer) =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  const labelled = (tree: Renderer.ReactTestRenderer, label: string) =>
    tree.root.findAll(node => node.props.accessibilityLabel === label);
  const EMPTY = 'This agent hasn’t shared messages from this session.';

  test('groups reply actions and shows one collapsed activity per turn without a duplicate working indicator', async () => {
    const load = jest.fn().mockResolvedValue({ ...report, activity: [
      { kind: 'you', id: 1, text: 'Review my draft', at: Date.now() - 65000 },
      { kind: 'agent', id: 2, text: 'Two issues.' },
      { kind: 'agent', id: 3, text: 'Next step' },
      { kind: 'work', id: 4, text: '2 steps: read 2 files' },
      { kind: 'agent', id: 5, text: 'Done.' },
      { kind: 'work', id: 6, text: '1 step: ran 1 command' },
    ] });
    let tree!: Renderer.ReactTestRenderer;
    const count = (id: string) => tree.root.findAllByType(View).filter(node => node.props.testID === id).length;
    const working = { ...task, state: 'working' as const };
    try {
      await Renderer.act(async () => { tree = Renderer.create(element(load, { task: working })); });
      expect(count('chat-agent')).toBe(3);
      expect(count('reply-author')).toBe(0);
      expect(labelled(tree, 'Message options').filter(n => typeof n.props.onPress === 'function')).toHaveLength(2);
      expect(labelled(tree, 'Copy the answer')).toHaveLength(0);
      expect(count('turn-progress')).toBe(0);
      expect(count('chat-work')).toBe(1);
      expect(JSON.stringify(tree.toJSON())).not.toContain('ran 1 command');
      const toggle = labelled(tree, 'Activity').find(n => typeof n.props.onPress === 'function');
      await Renderer.act(async () => toggle!.props.onPress());
      expect(JSON.stringify(tree.toJSON())).toContain('read 2 files');
      expect(JSON.stringify(tree.toJSON())).toContain('ran 1 command');
      expect(wordsOf(tree).flat(Infinity)).toContain('Next step');
      await Renderer.act(() => tree.update(element(load, { task: { ...working, waitingOn: { monitors: 1, shells: 0 } } })));
      expect(count('turn-progress')).toBe(0);
      await Renderer.act(() => tree.update(element(load, { task: { ...working, state: 'waiting' } })));
      expect(count('turn-progress')).toBe(0);
      await Renderer.act(() => tree.update(element(load, { task: working, host: { ...host, online: false } })));
      expect(count('turn-progress')).toBe(0);
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test('a decline-only request leaves an unfinished draft intact', async () => {
    const load = jest.fn().mockResolvedValue(report);
    const changeDraft = jest.fn();
    const request: Request = {id:'only-no',kind:'question',question:'This profile can’t display the form.',choices:['Decline request']};
    const page = (waiting: boolean) => {
      const current: Task = {...task,agent:'Codex',canSend:true,state:waiting?'waiting':'working',pending:waiting?[request]:[]};
      return element(load, {task:current,host:{...host,tasks:[current]},request:waiting?request:undefined,
        draft:{text:'Keep my next question'},changeDraft,onChat:jest.fn()});
    };
    let tree!: Renderer.ReactTestRenderer;
    try {
      await Renderer.act(async () => { tree = Renderer.create(page(false)); });
      expect(tree.root.findByType(ChatDock).props.draft.text).toBe('Keep my next question');
      await Renderer.act(async () => tree.update(page(true)));
      expect(tree.root.findAllByType(ChatDock)).toHaveLength(0);
      expect(tree.root.findByProps({testID:'answer-choice-0'})).toBeDefined();
      await Renderer.act(async () => tree.update(page(false)));
      expect(tree.root.findByType(ChatDock).props.draft.text).toBe('Keep my next question');
      expect(changeDraft).not.toHaveBeenCalled();
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test('a narrow portrait session keeps the account, location and mode visible with the full provider name in details', async () => {
    const before = { window: Dimensions.get('window'), screen: Dimensions.get('screen') };
    const phone = { width: 360, height: 790, scale: 2, fontScale: 1 };
    const load = jest.fn().mockResolvedValue(report);
    const agent = 'Codex · Company';
    let tree!: Renderer.ReactTestRenderer;
    try {
      await Renderer.act(() => Dimensions.set({ window: phone, screen: phone }));
      await Renderer.act(async () => { tree = Renderer.create(element(load, { task: { ...task, agent } })); });
      const nav = tree.root.findByProps({ testID: 'session-navigation-band' });
      const words = nav.findAllByType(Text).map(node => node.props.children);
      expect(words).toEqual(expect.arrayContaining([task.title, 'Company', host.name + ' · ' + task.folder, 'Open agent']));
      expect(labelled(tree, agent).length).toBeGreaterThan(0);
      expect(tree.root.findAllByProps({testID:'session-identity'})).toHaveLength(0);
      await Renderer.act(async () => labelled(tree, 'Session details').find(node => typeof node.props.onPress === 'function')!.props.onPress());
      expect(wordsOf(tree).flat(Infinity)).toContain(agent);
    } finally {
      await Renderer.act(() => tree?.unmount());
      await Renderer.act(() => Dimensions.set(before));
    }
  });

  test('landscape shows the host status and only animates an active turn with Details closed', async () => {
    const before = { window: Dimensions.get('window'), screen: Dimensions.get('screen') };
    const landscape = { width: 852, height: 450, scale: 1, fontScale: 1 };
    await Renderer.act(() => Dimensions.set({ window: landscape, screen: landscape }));
    const load = jest.fn(() => new Promise<PhoneSessionReport>(() => {}));
    const working = { ...task, state: 'working' as const };
    const waiting = { ...working, waitingOn: { monitors: 1, shells: 1 } };
    let tree!: Renderer.ReactTestRenderer;
    try {
      await Renderer.act(async () => { tree = Renderer.create(element(load, { task: waiting })); });
      const nav = () => tree.root.findByProps({ testID: 'session-navigation-band' });
      const words = () => nav().findAllByType(Text).map(node => node.props.children);
      expect(words()).toContain(host.name);
      expect(words()).toContain('Background · 1 monitor and 1 shell');
      expect(nav().findAllByType(Spin)).toHaveLength(0);
      await Renderer.act(() => tree.update(element(load, { task: working })));
      expect(words()).toContain('Working');
      expect(nav().findByType(Spin).props.on).toBe(true);
      await Renderer.act(() => tree.update(element(load, { task: working, host: { ...host, online: false } })));
      expect(words()).toContain('Offline');
      expect(nav().findAllByType(Spin)).toHaveLength(0);
    } finally {
      await Renderer.act(() => tree?.unmount());
      await Renderer.act(() => Dimensions.set(before));
    }
  });

  test('landscape keeps the title and a details toggle visible while Chat is scrolled', async () => {
    const before = { window: Dimensions.get('window'), screen: Dimensions.get('screen') };
    const landscape = { width: 852, height: 450, scale: 1, fontScale: 1 };
    await Renderer.act(() => Dimensions.set({ window: landscape, screen: landscape }));
    const load = jest.fn().mockResolvedValue({
      ...report, model: 'Sonnet · high', usage: { readings: ['123 tokens'], limits: [{ label: 'Weekly', usedPercent: 17 }] },
    });
    let tree!: Renderer.ReactTestRenderer;
    try {
      await Renderer.act(async () => { tree = Renderer.create(element(load)); });
      const toggle = () => labelled(tree, 'Session details').find(node => typeof node.props.onPress === 'function')!;
      const navigation = () => tree.root.findByProps({ testID: 'session-navigation-band' });
      const header = () => StyleSheet.flatten(navigation().props.style);
      const thread = tree.root.findByType(ScrollView);
      const scrollToEnd = jest.spyOn(thread.instance, 'scrollToEnd');
      expect(toggle().props.accessibilityState.expanded).toBe(false);
      const collapsed = header();
      expect(collapsed.borderBottomWidth).toBe(1);
      expect(wordsOf(tree).filter(word => word === task.title)).toHaveLength(1);
      expect(wordsOf(tree)).toContain(task.title);
      expect(wordsOf(tree)).not.toContain('Sonnet · high');
      await Renderer.act(async () => {
        thread.props.onScrollBeginDrag();
        thread.props.onScroll({ nativeEvent: {
          contentSize: { height: 1100 }, layoutMeasurement: { height: 210 }, contentOffset: { y: 220 },
        } });
        await toggle().props.onPress();
      });
      expect(toggle().props.accessibilityState.expanded).toBe(true);
      expect(header()).toEqual(collapsed);
      expect(wordsOf(tree)).toContain('Sonnet · high');
      expect(wordsOf(tree)).toContain('123 tokens');
      expect(wordsOf(tree).flat(Infinity)).toContain(host.name);
      expect(wordsOf(tree).flat(Infinity).join(' ')).toContain(task.folder);
      expect(wordsOf(tree).flat(Infinity)).toContain('Weekly');
      expect(tree.root.findAllByType(ScrollView)).toContain(thread);
      expect(scrollToEnd).not.toHaveBeenCalled();
      await Renderer.act(async () => tree.root.findAll(node =>
        node.props.title === 'Done' && typeof node.props.onPress === 'function')[0].props.onPress());
      expect(toggle().props.accessibilityState.expanded).toBe(false);
      expect(header()).toEqual(collapsed);
      expect(load).toHaveBeenCalledTimes(1);
    } finally {
      await Renderer.act(() => tree?.unmount());
      await Renderer.act(() => Dimensions.set(before));
    }
  });

  test('shows a live preview and reads the saved conversation while Chat is open', async () => {
    const history = { session: 's'.repeat(43), recorded: false, cursor: ['a'.repeat(43)] };
    const preview = { ...report, livePreview: true as const, history };
    let finish!: (value: PhoneSessionReport) => void;
    const saved = new Promise<PhoneSessionReport>(resolve => { finish = resolve; });
    const load = jest.fn().mockResolvedValueOnce(preview).mockReturnValueOnce(saved);
    let tree!: Renderer.ReactTestRenderer;
    try {
      await Renderer.act(async () => { tree = Renderer.create(element(load)); });
      expect(load).toHaveBeenCalledTimes(2);
      expect(tree.root.findAllByType(Text).some(node => [node.props.children].flat().join('') === 'The build finished.')).toBe(true);
      await Renderer.act(async () => finish({ ...report, history: { ...history, recorded: true },
        activity: [{ kind: 'agent', id: 2, text: 'Saved release notes.' }] }));
      expect(tree.root.findAllByType(Text).some(node => [node.props.children].flat().join('') === 'Saved release notes.')).toBe(true);
      expect(load).toHaveBeenCalledTimes(2);
    } finally {
      await Renderer.act(() => tree?.unmount());
    }
  });

  test('typing in the composer leaves existing transcript rows alone', async () => {
    const body = jest.fn(() => '**Build** finished.');
    const activity = [{ kind: 'agent', id: 1, get text() { return body(); } }];
    const load = jest.fn().mockResolvedValue({ ...report, activity });
    const chat = jest.fn();
    const answers: Answer[] = [];
    const writable = { ...task, canSend: true };
    function Page() {
      const [draft, changeDraft] = React.useState({ text: '' });
      return element(load, { task: writable, answers, draft, changeDraft, onChat: chat });
    }
    let tree!: Renderer.ReactTestRenderer;
    try {
      await Renderer.act(async () => { tree = Renderer.create(<Page />); });
      expect(body).toHaveBeenCalled();
      body.mockClear();
      const input = () => tree.root.findAllByProps({ testID: 'chat-message' })[0];
      for (const draft of ['r', 'ru', 'run']) {
        await Renderer.act(async () => input().props.onChangeText(draft));
        expect(input().props.value).toBe(draft);
      }
      expect(body).not.toHaveBeenCalled();
    } finally {
      await Renderer.act(() => tree?.unmount());
    }
  });

  test('coalesces streaming snapshots and reads questions and finished turns immediately', async () => {
    jest.useFakeTimers();
    const load = jest.fn().mockResolvedValue(report);
    let tree!: Renderer.ReactTestRenderer;
    const at = Date.now();
    const page = (second: number, state: Task['state'] = 'working', question?: Request) => {
      const current = { ...task, canSend: true, updatedAt: at + second * 1000, state, pending: question ? [question] : [] };
      return element(load, {
        task: current, host: { ...host, tasks: [current] }, request: question,
        draft: { text: 'Keep my draft' }, changeDraft: jest.fn(), onChat: jest.fn(),
      });
    };
    try {
      await Renderer.act(async () => { tree = Renderer.create(page(0)) });
      await Renderer.act(async () => tree.update(page(1)));
      expect(load).toHaveBeenCalledTimes(2);
      await Renderer.act(async () => tree.update(page(2)));
      await Renderer.act(async () => tree.update(page(3)));
      expect(load).toHaveBeenCalledTimes(2);
      await Renderer.act(async () => jest.advanceTimersByTime(2000));
      expect(load).toHaveBeenCalledTimes(3);
      await Renderer.act(async () => tree.update(page(4)));
      await Renderer.act(async () => tree.update(page(5, 'working', { id: 'next-step', kind: 'question', question: 'Keep going?', choices: ['Continue', 'Stop'] })));
      expect(load).toHaveBeenCalledTimes(4);
      await Renderer.act(async () => tree.update(page(6, 'idle')));
      expect(load).toHaveBeenCalledTimes(5);
      expect(tree.root.findAll(node => node.props.value === 'Keep my draft').length).toBeGreaterThan(0);
    } finally {
      await Renderer.act(() => tree?.unmount());
      jest.useRealTimers();
    }
  });

  test.each([false, true])('a scheduled chat check joins a pending refresh, failure %s', async fails => {
    jest.useFakeTimers();
    let finish!: () => void;
    const pending = new Promise<PhoneSessionReport>((resolve, reject) => {
      finish = () => {
        if (fails) reject(new Error('That report is unavailable.'));
        else resolve(report);
      };
    });
    const load = jest.fn().mockResolvedValue(report)
      .mockResolvedValueOnce(report).mockReturnValueOnce(pending);
    let tree!: Renderer.ReactTestRenderer;
    const at = Date.now();
    const page = (updatedAt: number) => element(load, { task: { ...task, updatedAt } });
    try {
      await Renderer.act(async () => { tree = Renderer.create(page(at)); });
      await Renderer.act(async () => jest.advanceTimersByTime(59_500));
      await Renderer.act(async () => tree.update(page(at + 1)));
      expect(load).toHaveBeenCalledTimes(2);

      await Renderer.act(async () => jest.advanceTimersByTime(1_000));
      expect(load).toHaveBeenCalledTimes(2);
      await Renderer.act(async () => finish());
      const settledReads = fails ? 3 : 2;
      expect(load).toHaveBeenCalledTimes(settledReads);

      await Renderer.act(async () => jest.advanceTimersByTime(59_999));
      expect(load).toHaveBeenCalledTimes(settledReads);
      await Renderer.act(async () => jest.advanceTimersByTime(1));
      expect(load).toHaveBeenCalledTimes(settledReads + 1);
    } finally {
      await Renderer.act(() => tree?.unmount());
      jest.useRealTimers();
    }
  });

  test('shows no sign for a short wait, a loading sign for a long one, and says nothing about an empty session before it knows', async () => {
    jest.useFakeTimers();
    let arrive!: (value: PhoneSessionReport) => void;
    const load = jest.fn(
      () => new Promise<PhoneSessionReport>(resolve => (arrive = resolve)),
    );
    let tree: Renderer.ReactTestRenderer | undefined;
    try {
      await Renderer.act(async () => {
        tree = Renderer.create(element(load));
      });
      const loading = () => labelled(tree!, 'Loading the conversation').length;
      // A read that comes back within a quarter of a second shows no sign at all: nothing blinks.
      expect(loading()).toBe(0);
      expect(wordsOf(tree!)).not.toContain(EMPTY);
      await Renderer.act(async () => jest.advanceTimersByTime(250));
      expect(loading()).toBeGreaterThan(0);
      expect(wordsOf(tree!)).not.toContain(EMPTY);
      await Renderer.act(async () => arrive({ ...report, activity: [] }));
      expect(loading()).toBe(0);
      expect(wordsOf(tree!)).toContain(EMPTY);
    } finally {
      await Renderer.act(() => tree?.unmount());
      jest.useRealTimers();
    }
  });
  test.each([
    ['an unavailable report', 'That report is unavailable.', 'Could not load the conversation.'],
    ['a clock difference', REQUEST_TIME_ERROR, REQUEST_TIME_ERROR],
  ])('explains %s and reads the conversation again on Try again', async (_name, reason, shown) => {
    const load = jest
      .fn()
      .mockRejectedValueOnce(new Error(reason))
      .mockResolvedValueOnce(report);
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(load));
    });
    expect(wordsOf(tree)).toContain(shown);
    expect(wordsOf(tree)).not.toContain(EMPTY);
    expect(labelled(tree, 'Loading the conversation')).toHaveLength(0);
    const again = tree.root
      .findAll(node => typeof node.props.onPress === 'function')
      .find(node =>
        node
          .findAllByType(Text)
          .some(child => child.props.children === 'Try again'),
      );
    await Renderer.act(async () => again?.props.onPress());
    expect(load).toHaveBeenCalledTimes(2);
    expect(wordsOf(tree)).not.toContain(shown);
    await Renderer.act(() => tree.unmount());
  });

  test('keeps what was read while the computer is offline, and hides it when the session is no longer shared', async () => {
    const load = jest.fn().mockResolvedValue(report);
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(load));
    });
    // A message is drawn as its Markdown parts: read them together.
    const said = () =>
      tree.root
        .findAllByType(Text)
        .some(
          node =>
            [node.props.children].flat().join('') === 'The build finished.',
        );
    expect(said()).toBe(true);

    // The computer goes to sleep: it lists no session any more, the page stays as it was read.
    const offline = { ...host, online: false, canAct: false, tasks: [] };
    await Renderer.act(async () =>
      tree.update(element(load, { host: offline, task: undefined })),
    );
    expect(said()).toBe(true);
    expect(wordsOf(tree)).toContain('Build server is offline.');
    expect(wordsOf(tree)).toContain('Sending unavailable');
    expect(load).toHaveBeenCalledTimes(1);

    // It is back and no longer lists the session: what it shared before is not shown on.
    await Renderer.act(async () =>
      tree.update(
        element(load, { host: { ...host, tasks: [] }, task: undefined }),
      ),
    );
    expect(said()).toBe(false);
    expect(wordsOf(tree)).toContain('This session is no longer shared.');
    // Going offline again does not bring that withdrawn conversation back.
    await Renderer.act(async () =>
      tree.update(element(load, { host: offline, task: undefined })),
    );
    expect(said()).toBe(false);

    // It stops sharing its sessions' contents: the same.
    await Renderer.act(async () => tree.update(element(load)));
    expect(said()).toBe(true);
    await Renderer.act(async () =>
      tree.update(element(load, { host: { ...host, phoneReports: false } })),
    );
    expect(said()).toBe(false);
    await Renderer.act(() => tree.unmount());
  });

  test('shows the last confirmed session date through an offline transition and clears it after withdrawal', async () => {
    const at = Date.UTC(2026, 10, 28, 12, 34);
    const dated = { ...task, updatedAt: at };
    const display = 'Updated ' + new Intl.DateTimeFormat(undefined, {
      year: 'numeric', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit',
    }).format(at);
    const load = jest.fn().mockResolvedValue(report);
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(load, { task: dated, host: { ...host, tasks: [dated] } }));
    });
    expect(wordsOf(tree)).not.toContain(display);
    await Renderer.act(async () => labelled(tree,'Session details').find(node => node.props.onPress)!.props.onPress());
    expect(wordsOf(tree)).toContain(display);
    const offline = { ...host, online: false, tasks: [] };
    await Renderer.act(async () => tree.update(element(load, { task: undefined, host: offline })));
    expect(wordsOf(tree)).toContain(display);
    await Renderer.act(async () => tree.update(element(load, { task: undefined, host: { ...host, tasks: [] } })));
    expect(wordsOf(tree)).not.toContain(display);
    await Renderer.act(async () => tree.update(element(load, { task: undefined, host: offline })));
    expect(wordsOf(tree)).not.toContain(display);
    await Renderer.act(() => tree.unmount());
  });

  test('drops an outstanding conversation read after its host stops sharing', async () => {
    const kept = new Map();
    let arrive!: (value: PhoneSessionReport) => void;
    const load = jest.fn(
      () =>
        new Promise<PhoneSessionReport>(resolve => {
          arrive = resolve;
        }),
    );
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(load, { kept }));
    });
    await Renderer.act(async () =>
      tree.update(
        element(load, { kept, host: { ...host, phoneReports: false } }),
      ),
    );
    await Renderer.act(async () => arrive(report));
    expect(kept.size).toBe(0);
    expect(wordsOf(tree)).toContain(
      'Only the session overview is shared from Build server.',
    );
    await Renderer.act(() => tree.unmount());
  });

  test('a session opened while its computer is offline says that nothing was saved', async () => {
    const load = jest.fn().mockResolvedValue(report);
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(
        element(load, {
          host: { ...host, online: false, canAct: false, tasks: [] },
          task: undefined,
        }),
      );
    });
    expect(load).not.toHaveBeenCalled();
    expect(
      tree.root
        .findAllByType(Text)
        .some(node =>
          String(node.props.children).includes(
            'No conversation was saved on this phone',
          ),
        ),
    ).toBe(true);
    await Renderer.act(() => tree.unmount());
  });

  test('opens the latest message after native layout even if the previous visit scrolled back', async () => {
    const load = jest.fn().mockResolvedValue(report);
    const kept = new Map();
    const open = async () => {
      let tree!: Renderer.ReactTestRenderer;
      await Renderer.act(async () => {
        tree = Renderer.create(element(load, { kept }));
      });
      const view = tree.root.findByType(ScrollView);
      const scrollTo = jest.spyOn(view.instance, 'scrollTo').mockClear();
      const scrollToEnd = jest.spyOn(view.instance, 'scrollToEnd').mockClear();
      const viewport = () =>
        view.props.onLayout({ nativeEvent: { layout: { height: 400 } } });
      const content = (height: number) =>
        view.props.onContentSizeChange(350, height);
      return { tree, view, scrollTo, scrollToEnd, viewport, content };
    };
    const first = await open();
    await Renderer.act(async () => {
      first.viewport();
      first.content(1600);
      first.view.props.onScrollBeginDrag();
      first.view.props.onScroll({
        nativeEvent: {
          contentSize: { height: 1600 },
          layoutMeasurement: { height: 400 },
          contentOffset: { y: 290 },
        },
      });
    });
    expect(first.scrollToEnd).toHaveBeenCalled();
    expect(labelled(first.tree, 'Go to the latest').length).toBeGreaterThan(0);
    await Renderer.act(() => first.tree.unmount());
    const second = await open();
    await Renderer.act(async () => second.content(1800));
    expect(second.scrollToEnd).not.toHaveBeenCalled();
    await Renderer.act(async () => second.viewport());
    expect(second.scrollTo).not.toHaveBeenCalled();
    expect(second.scrollToEnd).toHaveBeenCalledWith({ animated: false });
    expect(labelled(second.tree, 'Go to the latest')).toHaveLength(0);
    await Renderer.act(() => second.tree.unmount());
  });

  test('Continue opens the original saved Codex session once and leaves the draft alone', async () => {
    const token = 'd'.repeat(43);
    const saved: Task = { ...task, key: 'codex:saved', state: 'idle', mine: false, canRead: true, handoff: {kind:'saved', token} };
    const load = jest.fn().mockResolvedValue({ ...report, task: saved.key });
    let finish!: () => void;
    const chat = jest.fn(() => new Promise<undefined>(resolve => { finish = () => resolve(undefined); }));
    const changeDraft = jest.fn();
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(load, {
        task: saved, sessionKey: saved.key, host: { ...host, role: 'server', tasks: [saved] },
        onChat: chat, changeDraft, draft: {text:'My private draft'},
      }));
    });
    try {
      const press = tree.root.findAllByType(Button).find(item => item.props.title === 'Continue')!.props.onPress;
      await Renderer.act(async () => { press(); press(); });
      expect(chat).toHaveBeenCalledTimes(1);
      expect(chat).toHaveBeenCalledWith({what:'take-over',token});
      expect(wordsOf(tree)).toContain('Opening…');
      await Renderer.act(async () => { finish(); });
      expect(changeDraft).not.toHaveBeenCalled();
    } finally { await Renderer.act(() => tree.unmount()); }
  });

  test('a server Codex history points to the managing desktop when access or sign-in needs review', async () => {
    const saved: Task = { ...task, key: 'codex:saved', state: 'idle', mine: false, canRead: true };
    const load = jest.fn().mockResolvedValue({ ...report, task: saved.key });
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(load, {
        task: saved, sessionKey: saved.key, host: { ...host, role: 'server', tasks: [saved] },
      }));
    });
    try {
      expect(wordsOf(tree)).toContain('On the managing computer, check this phone’s Chat and Terminal access to Build server and the Codex sign-in.');
      expect(wordsOf(tree)).not.toContain('Continue');
    } finally { await Renderer.act(() => tree.unmount()); }
  });

  test('each confirmed prompt sticks through its own replies and releases for the next turn or a small viewport', async () => {
    const load = jest.fn().mockResolvedValue({ ...report, progress: 'Checking the next item', activity: [
      { id: 1, kind: 'you', text: 'Earlier.' },
      { id: 2, kind: 'agent', text: 'Done.' },
      { id: 3, kind: 'you', text: 'Replying to “The original message”: Latest question.', delivery: 'delivered' },
      { id: 4, kind: 'agent', text: 'The report.' },
      { id: 5, kind: 'you', text: 'Later.', queued: true },
    ] });
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => { tree = Renderer.create(element(load)); });
    try {
      const thread = () => tree.root.findByType(ScrollView);
      const turns = () => tree.root.findAllByType(View).filter(node => node.props.testID === 'turn-section');
      const headings = () => tree.root.findAllByType(View).filter(node => node.props.testID === 'turn-heading');
      const prompt = () => headings()[1];
      const layout = (y: number, height: number) => ({nativeEvent: {layout: {y, height}}});
      expect(tree.root.findAllByType(View).filter(node => node.props.testID === 'chat-prompt')).toHaveLength(3);
      expect(prompt().findAllByType(Text).map(t => t.props.children).flat(Infinity)).toContain('Latest question.');
      await Renderer.act(() => {
        thread().props.onLayout(layout(0, 450));
        expect(turns()).toHaveLength(2);
        expect(headings()).toHaveLength(2);
        turns()[0].props.onLayout(layout(12, 152));
        headings()[0].props.onLayout(layout(0, 64));
        turns()[1].props.onLayout(layout(180, 760));
        prompt().props.onLayout(layout(0, 72));
      });
      // A pinned heading must not add a blank viewport under short replies, even with a queued message.
      const minHeight = () => StyleSheet.flatten(tree.root.findByProps({ testID: 'session-conversation' }).props.style).minHeight;
      expect(minHeight()).toBeUndefined();
      const quote = () => prompt().findAllByType(Text).find(node => node.props.children === 'The original message')!;
      const toggleQuote = async (label: string) => Renderer.act(async () => {
        prompt().findAll(node => node.props.accessibilityLabel === label && typeof node.props.onPress === 'function')[0].props.onPress();
      });
      expect(quote().props.numberOfLines).toBe(2);
      await toggleQuote('Show quoted text');
      expect(quote().props.numberOfLines).toBeUndefined();
      await toggleQuote('Collapse quoted text');
      expect(quote().props.numberOfLines).toBe(2);
      expect(StyleSheet.flatten(prompt().props.style)?.zIndex).toBe(1);
      const jump = (y: number) => thread().props.onScroll({
        nativeEvent: { contentSize: { height: 1500 }, layoutMeasurement: { height: 450 }, contentOffset: { y } },
      });
      // React Test Renderer leaves the native View at its last paint. Read the
      // animated styles attached to it after driving the actual scroll event.
      const animated = (id: string, index = 0) => {
        const view = tree.root.findAllByType(Animated.View).filter(node => node.props.testID === id)[index];
        const style = StyleSheet.flatten(view.props.style);
        return { opacity: style.opacity?.__getValue(), transform: [{ translateY: style.transform[0].translateY.__getValue() }] };
      };
      const shift = (i: number) => animated('turn-heading', i).transform[0].translateY;
      await Renderer.act(() => jump(39));
      expect(shift(0)).toBe(27);
      expect(shift(1)).toBe(0);
      await Renderer.act(() => jump(240));
      expect(shift(0)).toBe(88);
      expect(shift(1)).toBe(60);
      await Renderer.act(() => thread().props.onLayout(layout(0, 144)));
      expect(minHeight()).toBeUndefined();
      expect(StyleSheet.flatten(prompt().props.style)?.zIndex).toBeUndefined();
      await Renderer.act(() => thread().props.onLayout(layout(0, 450)));
      await Renderer.act(() => prompt().props.onLayout(layout(0, 212)));
      expect(StyleSheet.flatten(prompt().props.style)?.transform).toBeUndefined();
      const line = () => tree.root.findAllByType(View).find(node => node.props.testID === 'pinned-prompt-line');
      expect(line()?.props.accessibilityElementsHidden).toBe(true);
      expect(line()?.findAllByType(Text).map(t => t.props.children).flat(Infinity)).toContain('Latest question.');
      await Renderer.act(() => line()!.props.onLayout(layout(0, 44)));
      const scrollTo = jump;
      await Renderer.act(() => scrollTo(391));
      expect(animated('pinned-prompt-line').opacity).toBe(0);
      await Renderer.act(() => scrollTo(405));
      expect(animated('pinned-prompt-line')).toMatchObject({ opacity: 1, transform: [{ translateY: 225 }] });
      await Renderer.act(() => scrollTo(980));
      expect(animated('pinned-prompt-line').transform).toEqual([{ translateY: 716 }]);
      // A long activity log was replaced by a shorter report. Android can
      // leave the previous offset in place or send it with the new dimensions.
      await Renderer.act(() => thread().props.onContentSizeChange(390, 630));
      expect(animated('pinned-prompt-line').opacity).toBe(0);
      await Renderer.act(() => thread().props.onScroll({
        nativeEvent: { contentSize: { height: 630 }, layoutMeasurement: { height: 450 }, contentOffset: { y: 7152 } },
      }));
      expect(animated('pinned-prompt-line').opacity).toBe(0);
      await Renderer.act(() => scrollTo(180));
      expect(animated('pinned-prompt-line').opacity).toBe(0);
      await Renderer.act(() => thread().props.onLayout(layout(0, 144)));
      expect(line()).toBeUndefined();
      expect(wordsOf(tree)).toContain('Queued');
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test('read-only Chat shows an inline thumbnail and shares its pending load with the preview', async () => {
    const readOnly = { ...task, mine: false, canRead: true };
    const picture = 'a'.repeat(43);
    const uri = 'data:image/png;base64,iVBORw0KGgo=';
    const read = jest.fn().mockResolvedValue({ ...report, activity: [{
      kind: 'you', text: '', attachments: [{ name: 'Screenshot.png', picture }],
    }] });
    let finish!: (value: string) => void;
    const loadPicture = jest.fn((_id: string, _signal: AbortSignal, _maxBytes?: number) =>
      new Promise<string>(resolve => { finish = resolve; }));
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(read, { task: readOnly, host: { ...host, tasks: [readOnly] },
        canReply: false, loadPicture }));
    });
    expect(loadPicture).toHaveBeenCalledWith(picture, expect.anything(), 1024 * 1024);
    expect(wordsOf(tree)).toContain('Read-only conversation');
    const press = (title: string) => tree.root.findAllByType(Button).find(node => node.props.title === title)!.props.onPress();
    await Renderer.act(async () => press('View Screenshot.png'));
    expect(loadPicture).toHaveBeenCalledTimes(1);
    await Renderer.act(async () => finish(uri));
    expect(tree.root.findAllByType(Image).some(image => image.props.source?.uri === uri && image.props.accessibilityLabel === 'Screenshot.png')).toBe(true);
    await Renderer.act(async () => press('Close'));
    const inline = tree.root.findAllByType(Image).find(image => image.props.testID === 'chat-picture-thumbnail');
    expect(inline?.props.source.uri).toBe(uri);
    const thumbnail = labelled(tree, 'View Screenshot.png').find(node => typeof node.props.onPress === 'function')!;
    await Renderer.act(async () => thumbnail.props.onPress());
    expect(loadPicture).toHaveBeenCalledTimes(1);
    await Renderer.act(() => tree.unmount());
    expect(loadPicture.mock.calls[0][1].aborted).toBe(true);
  });

  test('a large picture loads on tap and its download cancels when the preview closes', async () => {
    const picture = 'a'.repeat(43);
    const read = jest.fn().mockResolvedValue({ ...report, activity: [{
      kind: 'you', text: '', attachments: [{ name: 'Large.png', picture }],
    }] });
    const loadPicture = jest.fn((_id: string, _signal: AbortSignal, maxBytes?: number) =>
      maxBytes ? Promise.resolve(null) : new Promise<string>(() => {}));
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => { tree = Renderer.create(element(read, { loadPicture })); });
    const press = (title: string) => tree.root.findAllByType(Button).find(node => node.props.title === title)!.props.onPress();
    await Renderer.act(async () => press('View Large.png'));
    expect(loadPicture).toHaveBeenCalledTimes(2);
    const [, signal, maxBytes] = loadPicture.mock.calls[1];
    expect(maxBytes).toBeUndefined();
    expect(signal.aborted).toBe(false);
    await Renderer.act(async () => press('Close'));
    expect(signal.aborted).toBe(true);
    await Renderer.act(() => tree.unmount());
  });

  test('keeps following through keyboard layout and queued receipts, while a drag, momentum or accessible scroll can read older messages', async () => {
    const load = jest.fn().mockResolvedValue(report);
    const chat = jest.fn().mockResolvedValue('queued');
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(
        element(load, {
          task: { ...task, canSend: true },
          draft: { text: 'Also check Linux.' },
          changeDraft: jest.fn(),
          onChat: chat,
        }),
      );
    });
    try {
      const thread = tree.root.findByType(ScrollView);
      const scrolled = (y: number, content: number, viewport: number) => ({
        nativeEvent: {
          contentOffset: { y },
          contentSize: { height: content },
          layoutMeasurement: { height: viewport },
        },
      });
      const latestButton = () =>
        tree.root.findAll(
          node =>
            node.props.accessibilityLabel === 'Go to the latest' &&
            typeof node.props.onPress === 'function',
        )[0];
      const end = jest.spyOn(thread.instance, 'scrollToEnd').mockClear();
      await Renderer.act(async () => {
        thread.props.onLayout({ nativeEvent: { layout: { height: 400 } } });
        thread.props.onContentSizeChange(350, 1400);
        thread.props.onScroll(scrolled(1000, 1400, 400));
        // Android can emit a scroll event with updated layout before JS gets the size callbacks.
        thread.props.onScroll(scrolled(950, 1700, 390));
        thread.props.onLayout({ nativeEvent: { layout: { height: 390 } } });
        thread.props.onContentSizeChange(350, 1700);
        thread.props.onScroll(scrolled(1310, 1700, 390));
      });
      expect(latestButton()).toBeUndefined();
      // Accessibility scrolls can arrive without a finger drag.
      await Renderer.act(async () =>
        thread.props.onScroll(scrolled(700, 1700, 390)),
      );
      expect(latestButton()).toBeDefined();
      await Renderer.act(async () => latestButton().props.onPress());
      await Renderer.act(async () => {
        thread.props.onScroll(scrolled(760, 1700, 390));
        thread.props.onScroll(scrolled(820, 1700, 390));
      });
      expect(latestButton()).toBeUndefined();
      // A drag can interrupt the jump and its momentum continues to the end.
      await Renderer.act(async () => {
        thread.props.onScrollBeginDrag();
        thread.props.onScrollEndDrag(scrolled(500, 1700, 390));
      });
      expect(latestButton()).toBeDefined();
      await Renderer.act(async () =>
        thread.props.onScroll(scrolled(1310, 1700, 390)),
      );
      expect(latestButton()).toBeUndefined();
      await Renderer.act(async () =>
        thread.props.onScroll(scrolled(640, 1700, 390)),
      );
      expect(latestButton()).toBeDefined();
      const send = tree.root.findAll(
        node =>
          node.props.testID === 'chat-send' &&
          typeof node.props.onPress === 'function',
      )[0];
      await Renderer.act(async () => send.props.onPress());
      expect(chat).toHaveBeenCalledTimes(1);
      end.mockClear();
      await Renderer.act(async () => {
        thread.props.onScroll(scrolled(705, 1700, 390));
        thread.props.onScroll(scrolled(705, 1840, 500));
        thread.props.onContentSizeChange(350, 1840);
        thread.props.onLayout({ nativeEvent: { layout: { height: 500 } } });
      });
      expect(latestButton()).toBeUndefined();
      expect(end).toHaveBeenCalledWith({ animated: false });
    } finally {
      await Renderer.act(() => tree.unmount());
    }
  });

  test('a message is in the conversation at the press, and the box stays above the keyboard', async () => {
    jest.useFakeTimers();
    // A phone of ordinary size with ordinary type: there the heading has a fixed place.
    const before = {
      window: Dimensions.get('window'),
      screen: Dimensions.get('screen'),
    };
    const phone = { width: 400, height: 856, scale: 2.5, fontScale: 1 };
    Dimensions.set({ window: phone, screen: phone });
    const listeners: Record<string, (event?: unknown) => void> = {};
    const listen = jest
      .spyOn(Keyboard, 'addListener')
      .mockImplementation((name, handler) => {
        listeners[name] = handler as (event?: unknown) => void;
        return { remove: jest.fn() } as never;
      });
    let answer!: (delivery: 'sent') => void;
    const chat = jest.fn(
      () => new Promise<'sent'>(resolve => (answer = resolve)),
    );
    const load = jest.fn().mockResolvedValue(report);
    let draft = { text: 'Run the lint step too.' };
    let tree: Renderer.ReactTestRenderer | undefined;
    try {
      await Renderer.act(async () => {
        tree = Renderer.create(
          element(load, {
            task: { ...task, canSend: true },
            onChat: chat,
            draft,
            changeDraft: update => {
              draft = update(draft);
            },
          }),
        );
      });
      // The page sits under a top bar of 84 and is 700 high; the tabs take the rest of an 848 screen.
      const page = tree!.root.findAll(
        node => typeof node.instance?.measureInWindow === 'function',
      )[0];
      page.instance.measureInWindow = (
        done: (x: number, y: number, w: number, h: number) => void,
      ) => done(0, 84, 400, 700);
      const root = () =>
        StyleSheet.flatten(tree!.root.findAllByType(View)[0].props.style);
      expect(root().paddingBottom).toBe(0);
      const thread = () => tree!.root.findAllByType(ScrollView)[0];
      const headingScrolls = () =>
        thread()
          .findAllByType(Text)
          .some(node => node.props.children === task.title);
      expect(headingScrolls()).toBe(false);
      const shown =
        listeners.keyboardWillChangeFrame ?? listeners.keyboardDidShow;
      const hidden = listeners.keyboardWillHide ?? listeners.keyboardDidHide;
      // The keyboard's top edge is at 500 on the screen: the page ends at 784, so 284 of it would be covered.
      await Renderer.act(async () =>
        shown({ endCoordinates: { screenY: 500 } }),
      );
      expect(root().paddingBottom).toBe(284);
      // The compact header keeps the mode switch reachable above the keys.
      expect(headingScrolls()).toBe(false);
      expect(labelled(tree!, 'Open agent').length).toBeGreaterThan(0);
      expect(
        thread().findAllByProps({ accessibilityLabel: 'Back to Tasks' }),
      ).toHaveLength(0);
      expect(labelled(tree!, 'Back to Tasks').length).toBeGreaterThan(0);
      await Renderer.act(async () => hidden());
      expect(root().paddingBottom).toBe(0);
      expect(headingScrolls()).toBe(false);
      expect(labelled(tree!, 'Session details').length).toBeGreaterThan(0);
      expect(tree!.root.findAllByType(Text).filter(child => child.props.children === task.title)).toHaveLength(1);

      const said = (words: string) =>
        tree!.root
          .findAllByType(Text)
          .filter(node => [node.props.children].flat().join('') === words)
          .length;
      const marked = (label: string) =>
        tree!.root
          .findAllByType(View)
          .filter(node => node.props.accessibilityLabel === label).length;
      const send = tree!.root.findAll(
        node =>
          node.props.accessibilityLabel === 'Send message' &&
          typeof node.props.onPress === 'function',
      )[0];
      await Renderer.act(async () => send.props.onPress());
      // The computer has not answered: the message is there with a clock, and the box is empty.
      expect(chat).toHaveBeenCalledTimes(1);
      expect(said('Run the lint step too.')).toBe(1);
      expect(marked('Sending')).toBe(1);
      expect(draft.text).toBe('');

      // It answers: one tick. Then its record of the conversation shows the message: still one card, two ticks.
      load.mockResolvedValue({
        ...report,
        activity: [
          ...report.activity,
          {
            kind: 'you',
            id: 2,
            text: 'Run the lint step too.',
            delivery: 'delivered',
          },
        ],
      });
      await Renderer.act(async () => answer('sent'));
      expect(marked('Sending')).toBe(0);
      expect(said('Run the lint step too.')).toBe(1);
      expect(marked('Delivered to agent')).toBe(1);

      // Much later the record's newest lines no longer hold the message: it does not come back as a card of its own.
      load.mockResolvedValue({
        ...report,
        activity: [{ kind: 'agent', id: 9, text: 'The lint step passes.' }],
      });
      await Renderer.act(async () =>
        tree!.update(
          element(load, {
            task: { ...task, canSend: true, updatedAt: 5 },
            onChat: chat,
            draft,
            changeDraft: update => {
              draft = update(draft);
            },
          }),
        ),
      );
      expect(said('The lint step passes.')).toBe(1);
      expect(said('Run the lint step too.')).toBe(0);
    } finally {
      await Renderer.act(() => tree?.unmount());
      listen.mockRestore();
      Dimensions.set(before);
      jest.useRealTimers();
    }
  });
});

describe('pressing something the computer has to do', () => {
  const task: Task = {
    key: 's',
    title: 'Check the release build',
    agent: 'Codex',
    state: 'working',
    folder: 'release',
    line: '',
    mine: true,
    canSend: true,
    canStop: true,
    pending: [],
  };
  const host: Device = {
    device: 'server',
    name: 'Build server',
    role: 'computer',
    online: true,
    canAct: true,
    phoneReports: true,
    tasks: [task],
  };
  const report: PhoneSessionReport = {
    kind: 'session',
    task: 's',
    usage: { readings: [], limits: [] },
    activity: [{ kind: 'agent', id: 1, text: 'The build finished.' }],
    queue: {
      revision: 'A'.repeat(43),
      canSend: false,
      messages: ['First note', 'Second note'],
    },
  };
  const element = (
    chat: jest.Mock,
    props: Partial<React.ComponentProps<typeof Session>> = {},
  ) => (
    <Session
      host={host}
      task={task}
      sessionKey="s"
      title={task.title}
      agent={task.agent}
      request={undefined}
      answers={[]}
      canReply
      active
      loadReport={jest.fn().mockResolvedValue(report)}
      onBack={jest.fn()}
      onReply={jest.fn()}
      onChat={chat}
      changeDraft={jest.fn()}
      {...props}
    />
  );
  const wordsOf = (tree: Renderer.ReactTestRenderer) =>
    tree.root.findAllByType(Text).map(node => node.props.children);
  const button = (tree: Renderer.ReactTestRenderer, label: string) =>
    tree.root.findAll(
      node =>
        node.props.accessibilityLabel === label &&
        typeof node.props.onPress === 'function',
    )[0];

  test('Chat updates a waiting command in place as the host reports its result', async () => {
    const summary = (text: string) => ({ ...report, activity: [{ kind: 'work', id: 2, text }] });
    const loadReport = jest.fn().mockResolvedValue(summary('1 step: waiting for approval'));
    const chat = jest.fn();
    const render = (state: typeof task.state, updatedAt: number) =>
      element(chat, { loadReport, task: { ...task, state, updatedAt } });
    let tree!: Renderer.ReactTestRenderer;
    const shown = () => JSON.stringify(tree.toJSON());
    try {
      await Renderer.act(async () => { tree = Renderer.create(render('waiting', 4)); });
      expect(shown()).not.toContain('waiting for approval');
      await Renderer.act(async () => button(tree, 'Activity').props.onPress());
      expect(shown()).toContain('waiting for approval');
      expect(shown()).not.toContain('ran 1 command');
      loadReport.mockResolvedValue(summary('1 step: command result pending'));
      await Renderer.act(async () => tree.update(render('working', 5)));
      expect(shown()).toContain('command result pending');
      expect(shown()).not.toContain('waiting for approval');
      loadReport.mockResolvedValue(summary('1 step: ran 1 command'));
      await Renderer.act(async () => tree.update(render('idle', 6)));
      expect(tree.root.findAllByProps({ testID: 'chat-work' }).filter(n => n.type === View)).toHaveLength(1);
      expect(shown()).toContain('ran 1 command');
      expect(shown()).not.toContain('command result pending');
    } finally {
      await Renderer.act(async () => tree?.unmount());
    }
  });

  test('quoting a whole answer preserves the draft and matches the host receipt only once', async () => {
    const chat = jest.fn().mockResolvedValue('sent');
    const activity: PhoneSessionReport['activity'] = [
      { kind: 'agent', text: 'Looking up the build.', id: 1 },
      { kind: 'work', text: '1 step: ran 1 command', id: 2 },
      { kind: 'agent', text: 'The **build** finished.', id: 3 },
      { kind: 'agent', text: '[Deploy](https://example.com/release) now?', id: 4 },
    ];
    const loadReport = jest.fn().mockResolvedValue({ ...report, activity });
    let draft: ChatDraft = { text: 'Yes please' };
    const render = (updatedAt = 4) => element(chat, {
      task: { ...task, state: 'idle', updatedAt }, loadReport, draft, changeDraft: update => { draft = update(draft); },
    });
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => { tree = Renderer.create(render()); });
    const quote = async () => {
      const options = tree.root.findAll(node => node.props.accessibilityLabel === 'Message options' &&
        typeof node.props.onPress === 'function').at(-1)!;
      await Renderer.act(async () => options.props.onPress());
      await Renderer.act(async () => button(tree, 'Quote this reply').props.onPress());
    };
    await quote();
    expect(draft).toEqual({ text: 'Yes please', quote: 'The build finished. Deploy now?' });
    await Renderer.act(async () => tree.update(render()));
    await Renderer.act(async () => button(tree, 'Remove quote').props.onPress());
    expect(draft).toEqual({ text: 'Yes please' });
    await quote();
    await Renderer.act(async () => tree.update(render()));
    await Renderer.act(async () => tree.root.findAllByProps({ testID: 'chat-message' })[0].props.onChangeText('Go ahead.'));
    await Renderer.act(async () => tree.update(render()));
    await Renderer.act(async () => button(tree, 'Send message').props.onPress());
    expect(chat).toHaveBeenCalledTimes(1);
    expect(chat).toHaveBeenCalledWith(expect.objectContaining({
      what: 'send-message', text: 'Go ahead.', quote: 'The build finished. Deploy now?',
    }));
    expect(draft).toEqual({ text: '' });
    await Renderer.act(async () => tree.update(render()));
    expect(wordsOf(tree)).toContain('The build finished. Deploy now?');
    loadReport.mockResolvedValue({ ...report, activity: [...activity, {
      kind: 'you', id: 5, text: 'Replying to “The build finished. Deploy now?”: Go ahead.', delivery: 'delivered',
    }] });
    await Renderer.act(async () => tree.update(render(5)));
    expect(wordsOf(tree).filter(t => t === 'The build finished. Deploy now?')).toHaveLength(1);
    expect(tree.root.findAllByProps({ testID: 'chat-prompt' }).filter(n => n.type === View)).toHaveLength(1);
    await Renderer.act(async () => tree.unmount());
  });

  test('a queued quote is a separate field and a slow save never clears the next draft', async () => {
    let draft: ChatDraft = { text: 'Run it.', quote: 'Test the changes?' };
    let save!: () => void;
    const queue = jest.fn().mockImplementation(() => new Promise<void>(resolve => { save = resolve; }));
    const chat = jest.fn();
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(chat, {
        host: { ...host, online: false }, task: { ...task, canSend: false }, onQueueReply: queue,
        draft, changeDraft: update => { draft = update(draft); },
      }));
    });
    await Renderer.act(async () => button(tree, 'Queue message').props.onPress());
    expect(queue).toHaveBeenCalledWith(expect.objectContaining({ text: 'Run it.', quote: 'Test the changes?' }));
    draft = { text: 'Another thought' };
    await Renderer.act(async () => save());
    expect(draft).toEqual({ text: 'Another thought' });
    expect(chat).not.toHaveBeenCalled();
    await Renderer.act(async () => tree.unmount());
  });

  test('a view-only reader can copy just the answer without sending a message or reading the clipboard', async () => {
    const clipboard = { setString: jest.fn(), getString: jest.fn() };
    const native = jest.requireActual<typeof import('react-native')>('react-native');
    const access = jest.spyOn(native, 'Clipboard', 'get').mockReturnValue(clipboard);
    const loadReport = jest.fn().mockResolvedValue({ ...report, activity: [
      { kind: 'you', id: 1, text: 'Status?' },
      { kind: 'work', id: 2, text: '1 step: ran 1 command' },
      { kind: 'agent', id: 3, text: 'It passed.' },
      { kind: 'agent', id: 4, text: 'No errors.' },
    ] });
    const chat = jest.fn();
    let tree!: Renderer.ReactTestRenderer;
    try {
      await Renderer.act(async () => { tree = Renderer.create(element(chat, { canReply: false, loadReport })); });
      expect(button(tree, 'Copy the answer')).toBeUndefined();
      await Renderer.act(async () => button(tree, 'Message options').props.onPress());
      expect(button(tree, 'Quote this reply')).toBeUndefined();
      expect(clipboard.setString).not.toHaveBeenCalled();
      await Renderer.act(async () => button(tree, 'Copy the answer').props.onPress());
      expect(clipboard.setString).toHaveBeenCalledWith('It passed.\n\nNo errors.');
      expect(clipboard.getString).not.toHaveBeenCalled();
      expect(wordsOf(tree)).toContain('Copied');
      expect(chat).not.toHaveBeenCalled();
    } finally {
      await Renderer.act(async () => tree?.unmount());
      access.mockRestore();
    }
  });

  test('preserves an oversized paste and allows sending after the draft is shortened', async () => {
    const chat = jest.fn().mockResolvedValue('sent');
    const long = 'x'.repeat(4001);
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(chat, { draft: { text: long } }));
    });
    const input = tree.root.findAllByProps({ testID: 'chat-message' })[0];
    expect(input.props.value).toBe(long);
    expect(input.props.maxLength).toBeUndefined();
    expect(wordsOf(tree)).toContain(
      'Shorten your message to 4,000 characters to send.',
    );
    expect(button(tree, 'Send message').props.disabled).toBe(true);
    await Renderer.act(async () =>
      button(tree, 'Send message').props.onPress(),
    );
    expect(chat).not.toHaveBeenCalled();
    const text = long.slice(1);
    await Renderer.act(async () =>
      tree.update(element(chat, { draft: { text } })),
    );
    expect(button(tree, 'Send message').props.disabled).toBe(false);
    const send = button(tree, 'Send message').props.onPress;
    await Renderer.act(async () => { send(); send(); });
    expect(chat).toHaveBeenCalledTimes(1);
    expect(chat).toHaveBeenCalledWith(
      expect.objectContaining({ what: 'send-message', text }),
    );
    await Renderer.act(() => tree.unmount());
  });

  test('missing or unreadable approval details leave the decision on the host', async () => {
    const chat = jest.fn();
    const base = { id: 'request', kind: 'command' as const, folder: '/demo', command: 'npm test', approval: 'a'.repeat(43) };
    for (const request of [
      { ...base, command: undefined }, { ...base, command: 'npm\u200b test' }, { ...base, folder: '' },
      { ...base, kind: 'question' as const }, { ...base, kind: 'edit' as const, files: [] },
    ]) {
      let tree!: Renderer.ReactTestRenderer;
      await Renderer.act(async () => {
        tree = Renderer.create(element(chat, { task: { ...task, state: 'waiting', pending: [request] } }));
      });
      try {
        expect(wordsOf(tree)).not.toContain('Approve once');
        expect(wordsOf(tree)).toContain('Continue on Build server');
      } finally {
        await Renderer.act(async () => tree.unmount());
      }
    }
    expect(chat).not.toHaveBeenCalled();
  });

  test('an unlinked session without a terminal exposes only its pending decision in Agents', async () => {
    const chat = jest.fn();
    const onReply = jest.fn();
    const question: Request = {id:'q',kind:'question',question:'Which build?',choices:['Preview','Stable']};
    const command: Request = {id:'permit',kind:'command',command:'npm test',folder:'/demo',approval:'a'.repeat(43)};
    const show = (request: Request, live=false) => element(chat, {
      task: {...task, state:'waiting',pending:[request]},
      request: request.kind==='question' ? request : undefined, onReply,
      terminalShown: true, terminal: <Text>{live?'Live terminal':'No terminal'}</Text>,
      onTerminal:live ? jest.fn() : undefined,
    });
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => { tree = Renderer.create(show(question)); });
    try {
      const decision = () => tree.root.findByProps({testID:'session-decision'});
      expect(decision().findAllByType(ChatDock)).toHaveLength(0);
      expect(decision().findAllByType(Text).map(node=>node.props.children)).toContain('Which build?');
      expect(onReply).not.toHaveBeenCalled();
      await Renderer.act(async () => decision().findByProps({testID:'answer-choice-1'}).props.onPress());
      expect(onReply).toHaveBeenCalledWith(1, expect.anything());
      await Renderer.act(async () => tree.update(show(command)));
      expect(decision().findAllByType(Button).map(node=>node.props.title)).toContain('Approve once');
      expect(chat).not.toHaveBeenCalled();
      await Renderer.act(async () => tree.update(show(command,true)));
      expect(tree.root.findAllByProps({testID:'session-decision'})).toHaveLength(0);
      expect(wordsOf(tree)).toContain('Live terminal');
      expect(chat).not.toHaveBeenCalled();
    } finally {
      await Renderer.act(async () => tree.unmount());
    }
  });

  test('a complete permission request can be answered in Chat on the phone', async () => {
    let confirm!: () => void;
    const chat = jest.fn(() => new Promise<undefined>(resolve => { confirm = () => resolve(undefined); }));
    const command = 'cd other-worktree && git status --short';
    const request = { kind: 'command' as const, id: 'review', command, folder: '/workspace', approval: 'a'.repeat(43) };
    const waiting = { ...task, state: 'waiting' as const, pending: [request] };
    const screen = (pending: Task, canReply = true) => element(chat, { task: pending, canReply });
    let tree!: Renderer.ReactTestRenderer;
    const reviewButton = (title: string) => tree.root.findAllByType(Button).find(node => node.props.title === title);
    await Renderer.act(async () => { tree = Renderer.create(screen(waiting)); });
    try {
      expect(wordsOf(tree)).toContain(command);
      expect(wordsOf(tree)).toContain(request.folder);
      expect(wordsOf(tree)).toContain('On Build server');
      expect(wordsOf(tree)).not.toContain('Continue on Build server');
      const allow = reviewButton('Approve once')!.props.onPress;
      await Renderer.act(async () => { allow(); allow(); });
      expect(chat).toHaveBeenCalledTimes(1);
      expect(chat).toHaveBeenLastCalledWith({ what: 'allow-once', request: request.id, token: request.approval });
      expect(reviewButton('Approving…')?.props.disabled).toBe(true);
      expect(reviewButton('Deny')?.props.disabled).toBe(true);
      await Renderer.act(async () => confirm());
      expect(reviewButton('Approve once')).toBeUndefined();
      expect(wordsOf(tree)).toContain('Approval sent to Build server.');

      const replacement = { ...request, approval: 'b'.repeat(43) };
      const next = { ...waiting, pending: [replacement] };
      await Renderer.act(async () => tree.update(screen(next)));
      expect(wordsOf(tree)).not.toContain('Approval sent to Build server.');
      await Renderer.act(async () => reviewButton('Deny')!.props.onPress());
      expect(chat).toHaveBeenLastCalledWith({ what: 'refuse-approval', request: request.id, token: replacement.approval });
      await Renderer.act(async () => confirm());
      expect(wordsOf(tree)).toContain('Refusal sent to Build server.');
      await Renderer.act(async () => tree.update(screen(waiting, false)));
      expect(reviewButton('Approve once')).toBeUndefined();
      expect(wordsOf(tree)).not.toContain('Refusal sent to Build server.');
    } finally {
      await Renderer.act(async () => tree.unmount());
    }
  });

  test('Stop looks pressed from the press until the computer says the task changed', async () => {
    let answer!: () => void;
    const chat = jest.fn(
      () =>
        new Promise<undefined>(resolve => (answer = () => resolve(undefined))),
    );
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(chat));
    });
    expect(wordsOf(tree)).not.toContain('Stopping…');
    const stop = button(tree, 'Stop task').props.onPress;
    await Renderer.act(async () => { stop(); stop(); });
    expect(chat).toHaveBeenCalledWith({ what: 'stop' });
    expect(wordsOf(tree)).toContain('Stopping…');
    expect(button(tree, 'Stop task').props.accessibilityState.busy).toBe(true);
    // A second press while it is on its way asks for nothing more.
    await Renderer.act(async () => button(tree, 'Stop task').props.onPress());
    expect(chat).toHaveBeenCalledTimes(1);
    await Renderer.act(async () => answer());
    expect(chat).toHaveBeenCalledTimes(1);
    expect(wordsOf(tree)).toContain('Stopping…');
    await Renderer.act(async () =>
      tree.update(element(chat, { task: { ...task, state: 'stopped' } })),
    );
    expect(wordsOf(tree)).not.toContain('Stopping…');
    await Renderer.act(() => tree.unmount());
  });

  test('a Stop the computer did not take is given back with its reason', async () => {
    const chat = jest
      .fn()
      .mockRejectedValue(new Error('Build server didn’t answer in time.'));
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(chat));
    });
    await Renderer.act(async () => button(tree, 'Stop task').props.onPress());
    expect(wordsOf(tree)).not.toContain('Stopping…');
    expect(wordsOf(tree)).toContain('Build server didn’t answer in time.');
    expect(button(tree, 'Stop task').props.accessibilityState.busy).toBe(false);
    await Renderer.act(() => tree.unmount());
  });

  test('a queued message leaves the list at the press and is back if the computer did not take it out', async () => {
    let refuse!: (failure: Error) => void;
    const chat = jest.fn(
      () => new Promise<undefined>((_resolve, reject) => (refuse = reject)),
    );
    let tree!: Renderer.ReactTestRenderer;
    await Renderer.act(async () => {
      tree = Renderer.create(element(chat));
    });
    expect(wordsOf(tree)).toEqual(
      expect.arrayContaining(['First note', 'Second note']),
    );
    const remove = button(tree, 'Remove queued message 1').props.onPress;
    await Renderer.act(async () => { remove(); remove(); });
    expect(chat).toHaveBeenCalledWith({
      what: 'manage-queue',
      revision: 'A'.repeat(43),
      action: 'remove',
      index: 0,
    });
    expect(wordsOf(tree)).not.toContain('First note');
    expect(wordsOf(tree)).toContain('Second note');
    // The other message keeps its own place in the computer's list while this one is on its way.
    expect(button(tree, 'Remove queued message 2').props.disabled).toBe(true);
    await Renderer.act(async () =>
      refuse(new Error('The queue changed on Build server.')),
    );
    expect(wordsOf(tree)).toContain('First note');
    expect(wordsOf(tree)).toContain('The queue changed on Build server.');
    expect(chat).toHaveBeenCalledTimes(1);
    await Renderer.act(() => tree.unmount());
  });
});
