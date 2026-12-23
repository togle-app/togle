import React from 'react';
import { AppState, Text, TextInput, View } from 'react-native';
import Renderer from 'react-test-renderer';
import { Workspace } from '../src/Workspace';
import { createPhoneClient, type PhoneState } from '../src/device-client';
import type { GeniQuery, GeniResponse, GeniSnapshot } from '../../src/shared/geni';

const mockWrite = jest.fn(async (_key: string, _value: unknown) => {});
jest.mock('../src/account', () => ({
  deviceStore: () => ({ read: async () => null, write: mockWrite }),
  tokenFor: async () => 'test-token',
}));
jest.mock('../src/config.generated', () => ({ config: { relay: 'ws://test.invalid/v1' } }));
jest.mock('../src/device-client', () => ({ createPhoneClient: jest.fn() }));

const now = Date.parse('2026-12-15T11:00:00Z');

function snapshot(host: string): GeniSnapshot {
  return {
    revision: 2, now, zone: 'Europe/Berlin', host, paused: false, enabled: true, proactive: false,
    epoch: 'epoch-1', reserve: 10, reused: 1, goal: null,
    assistant: 'Geni', presence: {active: [], suggestions: 'off'},
    checks: {frequency:'hourly', version:0, queued:[]},
    connection: { name: 'Work AI', model: 'planning-test', chatModel: null, available: true, tools: true, windows: [],
      routes: {quick: {name: 'Fast AI', model: 'reply-test', available: true, windows: []}},
      tokens: {requests: 1, input: 15, output: 66, cached: 0} },
    sessions: [{
      id: 'session', key: 'session', device: 'local', host, agent: 'Codex', runner: 'codex', title: 'Release notes',
      project: 'Example', status: 'Waiting', online: true, state: 'waiting', at: now, version: 'v1',
      requests: [{id: 'prompt', text: 'Which channel?', kind: 'question', canAnswer: true}],
      read: true, line: 'Preparing a draft', send: true, stop: true, yolo: { enabled: false, change: true },
    }],
    workers: [{
      id: 'local/codex', device: 'local', host, runner: 'codex', name: 'Codex', online: true, start: true,
      scope: 'scope1', folder: 'Example', windows: [{label: 'Today', usedPercent: 48}], measuredAt: now,
      busy: 1, auto: true, mailbox: false,
    }],
    insights: [{id: 'question', kind: 'waiting', title: 'Codex needs an answer', detail: 'Which channel?', priority: 2, sources: ['session']}],
    activity: [{id: 'activity', label: 'Read release notes', detail: 'Decision needed', at: now, session: 'session'}],
    runs: [{
      id: 'brief', agent: 'Claude Code', kind: 'inbox', title: 'Work briefing', worker: 'work/claude',
      host, at: now, sources: [], status: 'done', findings: [{
        title: 'Budget approval', next: 'Reply by noon', urgent: true, draft: 'I will review the estimate.',
      }],
    }],
    calendars: [{id: 'google', connected: true, configured: true}, {id: 'outlook', connected: false, configured: false}],
    schedules: [], skills: [], events: [], todos: [],
  };
}

let nextId = 0;
beforeAll(() => {
  // The native entry point installs getRandomValues before the app starts.
  if (!(globalThis as {crypto?: unknown}).crypto) {
    Object.defineProperty(globalThis, 'crypto', { value: {
      getRandomValues: (bytes: Uint8Array) => bytes.fill(++nextId),
    }});
  }
});

async function workspace(second = false, saved = false) {
  mockWrite.mockClear();
  const views: Record<string, GeniSnapshot> = {work: snapshot('Work laptop'), home: snapshot('Mac mini')};
  if (saved) {
    views.work.work = {links:[],inbox:[],suggestions:[]};
    views.work.todos = [{line:0,text:'Release notes',task:'session',done:false}];
  }
  const phone: PhoneState = {
    standing: 'member', link: 'member', connection: 'on', canPairDevices: true,
    devices: Object.entries(views).slice(0, second ? 2 : 1).map(([device, row]) => ({
      device, role: 'computer', name: row.host, online: true, canAct: true, geni: { allowed: true, revision: 1 },
      tasks: [{ key: 'session', title: 'Release notes', agent: 'Codex', line: 'Preparing a draft',
        state: 'waiting', folder: 'Example', mine: true, pending: [] }],
    })),
  };
  const query = jest.fn(async (device: string, value: GeniQuery): Promise<GeniResponse> => {
    const view = views[device];
    switch (value.op) {
      case 'discussion': {
        const item = view.work?.inbox.find(row => row.id === value.thread && row.member === value.member);
        return {op:'discussion',data:item ? [
          {id:'u1',run:item.run,at:item.at,role:'update',title:item.title,text:item.next},
          {id:'u2',run:item.run,at:item.at,role:'user',text:'When is this due?'},
          {id:'u3',run:item.run,at:item.at,role:'agent',text:'Friday afternoon.'},
          {id:'u4',run:item.run,at:item.at,role:'user',text:'What should I ask?'},
          {id:'u5',run:item.run,at:item.at,role:'agent',text:'Ask about the scope.'},
        ] : []};
      }
      case 'models': return {op: 'models', data: [{id:'small', label:'Fast model', tools:true}]};
      case 'snapshot': return {op: value.op, data: {...view}};
      case 'updates': return {op: value.op, data: [{id:'session', version:'v1', text:'Draft release notes are ready.', kind:'agent', at:now}]};
      case 'history': return {op: value.op, data: !view.paused ? [] : [{
        id:'saved', role:'assistant', at:now,
        text: value.mode === 'agents' ? 'An earlier agent reply' : value.event ? 'An earlier brief' : 'An earlier meeting reply',
        proposals:[{kind:'session', decision:{id:'session',version:'v1',action:'send',text:'Previously proposed'}}],
        sources:['session'],
      }]};
      case 'ask': return {op: value.op, data: {id: 'a-' + value.prompt.id, role: 'assistant', at: now, text: 'The draft is waiting.',
        ...(value.prompt.text === 'Check my email' ? {quickReplies:['Work','Personal','Both']} : {}),
        ...(value.prompt.text === 'What is at risk?' ? {proposals:[{kind:'open' as const,id:'session'}]} : {}),
        ...(value.prompt.text === 'Where can I check my jobs?' ? {ui:{action:'open' as const,screen:'calls' as const}} : {}),
        ...(!value.prompt.text.startsWith('Get updates') ? {} : { sources: ['session'], progress: {
          query: value.prompt.text, total: 1, rows: [{version: 'v1', text: 'Draft release notes are ready.'}],
        } })}};
      case 'change': {
        const c = value.request.change;
        if (value.request.epoch !== view.epoch) throw Error('Stale action');
        switch (c.op) {
          case 'todo': {
            const change = c.change;
            if (change.action==='done') view.todos = view.todos.map(item=>
              item.line===change.ref.line && item.text===change.ref.text ? {...item,done:change.done} : item);
            break;
          }
          case 'inbox-handle': view.work!.inbox = view.work!.inbox.map(row => row.id === c.id ?
            {...row,handled:c.handled,version:row.version+1} : row); break;
          case 'read-notices':
            if (view.notices?.version === c.version) view.notices = {...view.notices, count: 0};
            break;
          case 'model': view.connection.chatModel = c.model; view.connection.model = c.model || 'planning-test'; break;
          case 'todo-checks': view.checks = {version:1, queued:[], frequency:c.frequency}; break;
          case 'assistant-name': view.assistant = c.name; break;
          case 'pause': view.paused = c.paused; view.epoch += '-p'; break;
          case 'goal':
            view.goal = c.title ? {id:'goal1', title:c.title, sources:c.sources.map(s => s.id), missing:0} : null;
            return {op:'change', data:{message:'Saved', id:view.goal?.id}};
          case 'preference':
            if (view.memory) view.memory.notes = [{id: 'preference', area: c.area, text: c.text, version: 1}];
            break;
          case 'learn': if (view.memory) view.memory.enabled = c.enabled; break;
          case 'forget': if (view.memory) view.memory.notes = []; break;
          case 'space-switch':
            view.epoch += '-switched';
            view.spaces = view.spaces?.map(s => ({...s, current: s.id === c.id}));
            view.memory = undefined;
            break;
          case 'save-event': view.events = [{...c.draft, id: 'evt', version: 1, sources: []}]; break;
          case 'sources': view.events = [{...view.events[0], version: 2, sources: c.ids, reports:c.reports, approved:c.reviewed}]; break;
          case 'cancel-event': view.events = view.events.filter(e=>e.id!==c.id); break;
          case 'save-skill': view.skills = [{name: c.name, id: 'custom', key: c.key, instructions: c.instructions, version: 1}]; break;
        }
        return {op: 'change', data: {message: 'Updated', id: c.op === 'save-event' ? 'evt' : undefined}};
      }
    }
  });
  const more = jest.fn(async (_device: string) => {});
  const refreshGeni = jest.fn();
  let emit!: (value: PhoneState) => void;
  jest.mocked(createPhoneClient).mockImplementation(({onChange}) => {
    emit = onChange;
    onChange(phone);
    return {
      loadMoreSessions: more,
      refreshGeni,
      ready: Promise.resolve(), joinInvitation: jest.fn(), cancelPair: jest.fn(), queryGeni: query,
      openInvite: jest.fn(), confirmAdd: jest.fn(), cancelAdd: jest.fn(),
      readReport: jest.fn(), close: jest.fn(), answer: jest.fn(), chat: jest.fn(),
    };
  });
  let tree!: Renderer.ReactTestRenderer;
  await Renderer.act(async () => {
    tree = Renderer.create(<Workspace userId="u" email="owner@example.test" plan="pro" header={<Text>Togle app bar</Text>} />);
  });
  const button = (name: string) => {
    const nodes = tree.root.findAll(n => typeof n.props.onPress === 'function');
    return nodes.find(n => n.props.accessibilityLabel === name) ??
      nodes.find(n => n.findAllByType(Text).some(t => t.props.children === name));
  };
  const press = (name: string) => Renderer.act(async () => {
    const node = button(name);
    if (!node) throw new Error('Missing button ' + name);
    if (node.props.disabled) throw new Error('Disabled button ' + name);
    await node.props.onPress();
  });
  const field = (label: string) => tree.root.findAllByType(TextInput).find(n => n.props.accessibilityLabel === label);
  const change = (label: string, value: string) => Renderer.act(async () => { field(label)!.props.onChangeText(value); });
  const dispose = () => Renderer.act(() => tree.unmount());
  const writes = () => query.mock.calls.map(row => row[1]).filter(q => q.op === 'change').map(q => q.request.change);
  const labels = () => tree.root.findAllByType(Text).map(n => {
    const children = n.props.children;
    return Array.isArray(children) ? children.flat(Infinity).filter(c => typeof c === 'string').join('') : children;
  });
  const headings = () => tree.root.findAllByType(View).filter(n=>n.props.testID==='turn-heading')
    .flatMap(n=>n.findAllByType(Text).map(row=>row.props.children));
  return { query, button, press, field, change, writes, dispose, phone, emit, views, more, labels, refreshGeni, headings };
}

test('only opening general chat in the foreground acknowledges the current Geni badge', async () => {
  const {press, writes, views, labels, dispose} = await workspace();
  const initial = AppState.currentState;
  const listen = jest.spyOn(AppState, 'addEventListener');
  try {
    const version = '1'.repeat(32);
    views.work.notices = {version, count: 1};
    views.work.sessions[0].agent = 'Codex · Company';
    views.work.sessions[0].requests = [{id: 'extra', kind: 'command', text: 'npm run lint', canDecide: true}];
    AppState.currentState = 'background';
    await press('Ask Geni');
    expect(writes()).toEqual([]);
    await Renderer.act(async () => {
      AppState.currentState = 'active';
      for (const [event, listener] of listen.mock.calls) {
        if (event === 'change') listener('active');
      }
    });
    expect(writes()).toEqual([{op: 'read-notices', version}]);
    expect(views.work.notices.count).toBe(0);
    expect(labels()).toContain('Codex · Company needs approval');
    expect(labels()).toContain('Release notes · ' + views.work.host);
    expect(labels()).toContain('Review');
    expect(views.work.sessions[0].requests).toHaveLength(1);
  } finally {
    listen.mockRestore();
    AppState.currentState = initial;
    await dispose();
  }
});

test('an online desktop with no phone grant gives the Devices steps, rechecks and unlocks only on approval', async () => {
  const {phone, emit, query, press, field, writes, labels, refreshGeni, dispose} = await workspace();
  const host = phone.devices[0];
  const publish = (allowed: boolean, revision: number, canAct = true) => Renderer.act(async () => {
    emit({...phone, devices: [{...host, canAct, geni: {allowed, revision}}]});
  });
  try {
    await publish(false, 2, false);
    query.mockClear();
    await press('Ask Geni');
    expect(labels()).toContain('Desktop connected · Access needed');
    expect(labels().join(' ')).toContain('Turn on Allow control');
    await publish(false, 3);
    expect(labels().join(' ')).toContain('Review Geni access');
    expect(labels().join(' ')).not.toContain('Turn on Allow control');
    await press('Check again');
    expect(refreshGeni).toHaveBeenCalledWith('work');
    expect(labels()).toContain('Checking access…');
    await publish(false, 4);
    expect(labels()).toContain('Check again');
    expect(query).not.toHaveBeenCalled();
    expect(field('Ask Geni a question')).toBeUndefined();
    await publish(true, 5);
    expect(field('Ask Geni a question')).toBeDefined();
    expect(writes()).toEqual([]);
  } finally { await dispose(); }
})

test('unconfigured AI gives a local desktop action and offers an already connected computer', async () => {
  const {views,phone,emit,query,labels,press,button,field,dispose} = await workspace(true);
  try {
    views.work.connection.available = false;
    phone.devices[1].geni!.badge = {status:'online',count:0};
    await Renderer.act(async () => emit({...phone,devices:[...phone.devices]}));
    await press('Ask Geni');
    await press('Work laptop');
    expect(labels().join(' ')).toContain('Open Ask Geni on Work laptop and choose Set up AI');
    expect(field('Ask Geni a question')).toBeUndefined();
    expect(button('Choose skill')).toBeUndefined();
    await press('Use Mac mini');
    expect(field('Ask Geni a question')).toBeDefined();
    expect(query.mock.calls.every(([,q]) => ['snapshot','history'].includes(q.op))).toBe(true);
  } finally {await dispose();}
});

test('Tasks defers chat history and opening Ask Geni reads it once from the selected desktop',async () => {
  const {views,labels,press,query,dispose} = await workspace();
  try {
    expect(query.mock.calls.map(([,command])=>command.op)).toEqual(['snapshot']);
    views.work.paused = true;
    await press('Ask Geni');
    expect(query.mock.calls.filter(([,q])=>q.op==='history').map(([device])=>device)).toEqual(['work']);
    expect(labels().join(' ')).toContain('An earlier agent reply');
  } finally { await dispose(); }
});

test('only the last question offers profile replies, keeping an unsent message private',async () => {
  const {query,button,press,field,change,writes,dispose} = await workspace();
  try {
    await press('Ask Geni');
    await change('Ask Geni a question','Check my email');
    await press('Send to Geni');
    const first = query.mock.calls.map(([,command])=>command).find(command=>command.op==='ask');
    if (first?.op!=='ask') throw Error('Missing first question');
    expect(button('Both')).toBeDefined();
    await change('Ask Geni a question','Unsent question');
    await press('Personal');
    const last = query.mock.calls.map(([,command])=>command).filter(command=>command.op==='ask').at(-1);
    expect(last).toMatchObject({prompt:{choiceOf:'a-'+first.prompt.id,text:'Personal'}});
    expect(button('Both')).toBeUndefined();
    expect(field('Ask Geni a question')?.props.value).toBe('Unsent question');
    expect(writes()).toHaveLength(0);
  } finally { await dispose(); }
});

test('a private Inbox thread, unsent text, related work and manual schedule run use the selected desktop',async () => {
  const {views,change,query,press,field,writes,labels,dispose,headings} = await workspace();
  try {
    const v = views.work;
    v.context = 'work-context';
    const member = {id:'mail',role:'email' as const,worker:'local/codex',scope:'scope1',
      billing:'subscription' as const,auto:false,connector:'existing' as const};
    v.workers[0].profile = 'Work';
    v.team = [member];
    v.work = {inbox:[{id:'thread',member:member.id,version:2,at:now,run:'brief',title:'Budget next step',next:'Reply by noon',handled:false}],
      links:[{kind:'inbox',id:'thread',workId:'linked'}],suggestions:[]};
    v.runs[0].teamId = member.id;
    v.runs[0].job = 'check';
    v.runs[0].findings![0].thread = 'thread';
    v.schedules = [{id:'check',version:3,paused:false,due:now+60000,call:{kind:'inbox',timing:'weekdays',sources:[],
      team:{id:member.id,role:member.role},target:member.worker}}];
    v.todos = [{line:1,text:'Review budget FIN-12',done:false,workId:'linked'}];
    await press('Inbox');
    await press('Budget next step');
    expect(query).toHaveBeenCalledWith('work',{op:'discussion',context:'work-context',member:'mail',thread:'thread'});
    expect(headings()).toEqual(expect.arrayContaining(['When is this due?', 'What should I ask?']));
    expect(headings()).not.toContain('Friday afternoon.');
    await change('Ask Email · Work','Private draft');
    await press('Mark handled');
    expect(writes()).toEqual([{op:'inbox-handle',id:'thread',version:2,handled:true}]);
    await press('View task · FIN-12');
    expect(labels()).toContain('Review budget FIN-12');
    await press('1 source');
    await press('Budget next step');
    expect(field('Ask Email · Work')?.props.value).toBe('Private draft');
    await press('View schedule');
    expect(labels().join(' ')).toContain('Budget approval');
    await press('Chat with email agent');
    expect(field('Ask Email · Work')?.props.value).toBe('Private draft');
    await press('Back to Inbox');
    await press('Chat with Email · Work');
    expect(field('Ask Email · Work')?.props.value).toBe('');
    await press('Tasks');
    await press('Scheduled');
    await press('Search schedules');
    await change('Search schedules','missing');
    expect(labels()).toContain('No matching schedules.');
    await press('Close search');
    await press('Options for Email · Work');
    await press('Run now');
    expect(writes().at(-1)).toEqual({op:'run-job',id:'check',version:3});
    expect(query.mock.calls.every(([device]) => device === 'work')).toBe(true);
  } finally { await dispose(); }
});

test('Tasks opens a waiting command in its own session without issuing an answer', async () => {
  const {phone,emit,button,press,writes,dispose} = await workspace(false,true);
  try {
    const host = phone.devices[0];
    const task = {...host.tasks[0],pending:[{id:'review',kind:'command' as const,command:'npm run build'}]};
    await Renderer.act(async () => emit({...phone,devices:[{...host,tasks:[task]}]}));
    expect(button('Tasks')?.props.accessibilityState.selected).toBe(true);
    await press('Open Release notes');
    expect(button('Back to Tasks')).toBeDefined();
    expect(button('Tasks')?.props.accessibilityState.selected).toBe(true);
    await press('Tasks');
    await Renderer.act(async () => emit({...phone,devices:[{...host,canAct:false,tasks:[task]}]}));
    await press('Open Release notes');
    expect(button('Back to Tasks')).toBeDefined();
    expect(button('Approve once')).toBeUndefined();
    expect(writes()).toEqual([]);
  } finally { await dispose(); }
});

test('a saved item with a pending request appears once and a second device with the same task key stays separate', async () => {
  const {views,button,press,labels,writes,dispose} = await workspace(true);
  try {
    views.work.work = {links:[],inbox:[],suggestions:[]};
    views.work.todos = [{line:0,text:'Release checklist',task:'session',done:false}];
    await press('Ask Geni');
    await press('Work laptop');
    await press('Tasks');
    expect(labels().filter(label=>label==='Release checklist')).toHaveLength(1);
    expect(button('Open Release checklist')).toBeDefined();
    expect(button('Open Release notes')).toBeUndefined();
    expect(button('Start Release checklist')).toBeUndefined();
    expect(button('Important · 1')).toBeDefined();
    await press('Open Release checklist');
    expect(button('Back to Tasks')).toBeDefined();
    expect(button('Mark as done')).toBeDefined();
    expect(button('YOLO mode')).toBeUndefined();
    expect(writes()).toEqual([]);
    await press('Mark as done');
    expect(writes()).toEqual([{op:'todo',change:{action:'done',ref:{line:0,text:'Release checklist'},done:true}}]);
    expect(button('Reopen task')).toBeDefined();
    await press('Undo');
    expect(writes().at(-1)).toEqual({op:'todo',change:{action:'done',ref:{line:0,text:'Release checklist'},done:false}});
    await press('Open agent');
    expect(button('Agents')?.props.accessibilityState.selected).toBe(true);
    expect(labels()).toContain('Work laptop');
  } finally { await dispose(); }
});

test('starting and scheduling from Tasks opens the selected desktop for review first', async () => {
  const {views,press,labels,field,change,writes,dispose} = await workspace();
  try {
    views.work.work = {links:[],inbox:[],suggestions:[]};
    views.work.todos = [{line:0,text:'Verify the build',done:false}];
    views.work.workers[0].profile = 'Work';
    await press('Ask Geni');
    await press('Tasks');
    await press('Open Verify the build');
    await press('Start with an agent');
    expect(field('Task instructions')?.props.value).toBe('Verify the build');
    expect(labels()).toContain('Codex · Work · Work laptop');
    await press('Codex · Work · Work laptop');
    expect(labels()).toContain('Choose an agent');
    await press('Cancel');
    expect(labels()).toContain('Delegate to an agent');
    expect(writes()).toEqual([]);
    await press('Back');
    await press('Tasks');
    await change('Add a task','Review errors');
    await press('Task options');
    await press('Schedule a task');
    expect(field('Task instructions')?.props.value).toBe('Review errors');
    expect(labels()).toContain('Schedule a job');
    expect(writes()).toEqual([]);
    await press('Back');
    expect(field('Add a task')?.props.value).toBe('Review errors');
    await press('Scheduled');
    await press('Schedule a task');
    expect(field('Task instructions')?.props.value).toBe('');
    expect(writes()).toEqual([]);
  } finally { await dispose(); }
});

test('a team request stays in chat, and Tasks shows and manages the selected host’s actual schedule', async () => {
  const {press,views,change,query,writes,dispose,labels,button,field} = await workspace();
  try {
    views.work.team = [];
    views.work.schedules = [{id:'job1',version:4,due:now+600000,paused:false,call:{
      kind:'custom',instructions:'Check queue',target:'local/codex',timing:'weekdays',sources:[]}}];
    await press('Ask Geni');
    await change('Ask Geni a question', 'Set up a Slack agent');
    await press('Send to Geni');
    expect(query).toHaveBeenCalledWith('work',expect.objectContaining({op:'ask',prompt:expect.objectContaining({text:'Set up a Slack agent'})}));
    expect(field('Ask Geni a question')).toBeDefined();
    expect(button('My team')).toBeUndefined();
    expect(button('Geni settings')).toBeUndefined();
    expect(button('Manage agents')).toBeUndefined();
    expect(writes()).toHaveLength(0);
    await press('Tasks');
    expect(labels()).toContain('Scheduled');
    expect(labels()).not.toContain('Check queue');
    await press('Scheduled');
    expect(labels()).toContain('Check queue');
    await press('Options for Check queue');
    await press('Pause');
    expect(writes()).toEqual([{op:'schedule',id:'job1',version:4,action:'pause'}]);
  } finally { await dispose(); }
});
test('a UI request opens the selected desktop’s jobs on this phone without making a change', async () => {
  const {press, change, labels, writes, dispose} = await workspace();
  try {
    await press('Ask Geni');
    await change('Ask Geni a question','Where can I check my jobs?');
    await press('Send to Geni');
    expect(labels()).toContain('No schedules yet. Ask Geni to schedule a task.');
    expect(writes()).toHaveLength(0);
    await press('Ask Geni');
    expect(labels()).toContain('The draft is waiting.');
    await press('Open Scheduled jobs');
    expect(labels()).toContain('No schedules yet. Ask Geni to schedule a task.');
    expect(writes()).toHaveLength(0);
  } finally { await dispose(); }
});

test('choose a model and schedule selected desktop to-dos directly from chat', async () => {
  const { press, views, change, writes, dispose } = await workspace();
  try {
    const view = views.work;
    view.insights = [];
    view.sessions = [];
    view.workers[0].busy = 0;
    view.workers[0].login = {state:'verified', tag:'a'.repeat(32)};
    view.workers[0].confirmed = true;
    view.todos = [{line:0, text:'Check the build', done:false}, {line:1, text:'Draft the changelog', done:false}];
    await press('Ask Geni');
    await press('Choose skill'); await press('Chat model');
    await press('Fast model');
    expect(writes()).toContainEqual({op:'model', model:'small', previous:null});
    await press('Ask Geni');
    await change('Ask Geni a question', 'Check my to-dos daily');
    await press('Send to Geni');
    await press('Check the build');
    await press('Draft the changelog');
    expect(writes()).toHaveLength(1);
    await press('Start first and queue 1');
    expect(writes()).toContainEqual({op:'todo-checks', version:0, frequency:'daily',
      batch:{worker:'local/codex', scope:'scope1', items:[{line:0,text:'Check the build'}, {line:1,text:'Draft the changelog'}]}});
  } finally { await dispose(); }
});

test('Geni owns the tab header and hosts the existing invitation flow without duplicating it', async () => {
  const { phone, emit, labels, press, field, button, query, dispose } = await workspace();
  try {
    expect(query.mock.calls.map(([,request]) => request.op)).toEqual(['snapshot']);
    query.mockClear();
    await Renderer.act(async () => emit({standing: 'removed', link: 'off', needsInvitation: true, devices: []}));
    expect(labels()).toContain('Togle app bar');
    await press('Ask Geni');
    expect(labels()).not.toContain('Togle app bar');
    expect(labels().filter(text => text === 'Scan QR code')).toHaveLength(1);
    expect(button('Geni settings')).toBeUndefined();
    await press('Paste invitation');
    expect(field('Pairing invitation')).toBeDefined();
    expect(query).not.toHaveBeenCalled();
    await press('Tasks');
    expect(labels()).toContain('Togle app bar');
    expect(field('Pairing invitation')).toBeDefined();
    await press('Ask Geni');
    await Renderer.act(async () => emit({...phone}));
    expect(field('Pairing invitation')).toBeUndefined();
    expect(field('Ask Geni a question')).toBeDefined();
  } finally { await dispose(); }
});

test('a quiet desktop shows the original working session without asking agents for an update', async () => {
  const { views, labels, press, button, query, dispose } = await workspace();
  try {
    const view = views.work;
    view.insights = [];
    Object.assign(view.sessions[0], {state:'working', status:'Working', requests:[], line:'Assembling the changelog'});
    await press('Ask Geni');
    expect(labels()).not.toContain('Assembling the changelog');
    await press('Choose skill'); await press('Activity');
    expect(query.mock.calls.every(([, command]) => ['snapshot', 'history'].includes(command.op))).toBe(true);
    await press('Open session');
    expect(button('Agents')?.props.accessibilityState.selected).toBe(true);
    expect(button('Back to Agents')).toBeDefined();
    await press('Ask Geni');
    await press('Choose skill'); await press('Meetings');
    expect(button('Meeting help')).toBeUndefined();

    expect(button('Geni settings')).toBeUndefined();
    expect(button('New meeting')).toBeDefined();
    expect(labels()).toContain('Togle app bar');
  } finally { await dispose(); }
});

test('paused chat is read only and offers agent, general meeting and saved preparation conversations', async () => {
  const { press, views, button, query, labels, field, writes, dispose } = await workspace();
  try {
    views.work.events.push({id:'event', title:'Sprint planning', minutes:30, guests:[], sources:[], calendar:'local', hasChat:true, version:1});
    await press('Ask Geni');
    await press('Choose skill'); await press('Pause assistant');
    expect(labels().join(' ')).toContain('An earlier agent reply');
    expect(button('Review message')).toBeUndefined();
    expect(field('Ask Geni a question')).toBeUndefined();
    await press('Meeting history');
    expect(labels().join(' ')).toContain('An earlier meeting reply');
    await press('Sprint planning');
    expect(labels().join(' ')).toContain('An earlier brief');
    await press('General chat');
    expect(labels().join(' ')).toContain('An earlier agent reply');
    expect(writes()).toEqual([{op:'pause',paused:true}]);
    expect(query.mock.calls.some(([,q]) => q.op === 'ask' || q.op === 'updates')).toBe(false);
    await press('Resume Geni');
    expect(field('Ask Geni a question')).toBeDefined();
  } finally { await dispose(); }
});

test('a phone suggests sessions, asks for a plan on its desktop and keeps the original decision accessible', async () => {
  const { press, query, change, labels, field, button, writes, dispose } = await workspace();
  try {
    await press('Ask Geni');
    expect(button('Review blocker')).toBeUndefined();
    await press('Choose skill');
    await press('Set a goal');
    await change('What should the agents accomplish?', 'Finish the release');
    expect(labels().join(' ')).toContain('Suggested from the goal');
    await press('Save & plan');
    expect(writes()).toEqual([{op:'goal', title:'Finish the release',sources:[{id:'session', version:'v1'}]}]);
    expect(query.mock.calls.find(([,q]) => q.op === 'ask')?.[1]).toMatchObject({prompt:{intent:'goal', goalId:'goal1'}});
    await press('Ask Geni'); await press('Choose skill'); await press('Set a goal');
    expect(field('What should the agents accomplish?')?.props.value).toBe('Finish the release');

    await press('Clear goal');
    expect(button('Edit goal')).toBeUndefined();
    expect(writes().length).toBe(2);
  } finally { await dispose(); }
});

test('tracks the named assistant and the active and configured models of the selected desktop', async () => {
  const { press, button, field, change, views, labels, writes, dispose } = await workspace(true);
  try {
    views.work.presence!.active = [{kind: 'analysis', at: now, model: 'actual-model'}];
    await press('Ask Geni');
    await press('Work laptop');
    expect(button('Activity')).toBeUndefined();
    expect(labels().join(' ')).toContain('actual-model');
    await press('Choose skill'); await press('Activity');
    expect(labels()).toEqual(expect.arrayContaining(['Work AI · planning-test', 'Fast AI · reply-test']));
    await press('Ask Geni');
    await press('Choose skill'); await press('Assistant settings');
    await change('Assistant name', 'Mira');
    await press('Save name');
    expect(writes()).toEqual([{op: 'assistant-name', name: 'Mira'}]);
    await press('Ask Mira');
    expect(button('Ask Mira')).toBeDefined();
    expect(field('Ask Mira a question')).toBeDefined();
    await press('Choose skill'); await press('Pause assistant');
    expect(labels()).toContain('Mira is paused');
    await press('Resume Mira');
    await press('Choose desktop, Work laptop');
    await press('Mac mini');
    expect(button('Ask Mira')).toBeUndefined();
    expect(field('Ask Geni a question')).toBeDefined();
    expect(labels().join(' ')).not.toContain('actual-model');
  } finally { dispose(); }
});

test('Ask Geni has a tab, preserves context across Tasks and discards it across managers and lost grants', async () => {
  const { query, button, press, field, change, dispose, emit, phone } = await workspace(true);
  try {
    expect(button('Tasks')?.props.accessibilityState.selected).toBe(true);
    await press('Tasks');
    expect(button('Tasks')?.props.accessibilityState.selected).toBe(true);
    expect(button('Agent usage')).toBeDefined();
    expect(query).not.toHaveBeenCalled();
    await press('Ask Geni');
    expect(button('Ask Geni')?.props.accessibilityState.selected).toBe(true);
    expect(query).not.toHaveBeenCalled();
    await press('Work laptop');
    expect(mockWrite).toHaveBeenCalledWith('geni-desktop-v1', 'work');
    await change('Ask Geni a question', 'unfinished work question');
    await press('Choose skill'); await press('Activity');
    await press('Open session');
    expect(button('Agents')?.props.accessibilityState.selected).toBe(true);
    expect(button('Back to Agents')).toBeDefined();
    await press('Ask Geni');

    expect(field('Ask Geni a question')?.props.value).toBe('unfinished work question');
    await press('Choose desktop, Work laptop');
    await press('Mac mini');
    expect(field('Ask Geni a question')?.props.value).toBe('');
    await press('Choose skill'); await press('Pause assistant');
    expect(query).toHaveBeenCalledWith('home', expect.objectContaining({op: 'change', request: expect.objectContaining({
      change: {op: 'pause', paused: true},
    })}));
    expect(field('Ask Geni a question')).toBeUndefined();
    await press('Resume Geni');
    await change('Ask Geni a question', 'private draft');
    await Renderer.act(async () => {
      const devices = phone.devices.map(d => d.device === 'home' ? {...d, geni: {allowed: false, revision: 2}} : d);
      emit({...phone, devices});
    });
    expect(field('Ask Geni a question')).toBeUndefined();
    expect(button('Work laptop')).toBeDefined();
    await press('Work laptop');
    expect(field('Ask Geni a question')?.props.value).toBe('');
  } finally { await dispose(); }
});

test('reads progress in chat, reviews the exact version in Tasks and runs saved skills', async () => {
  const { query, button, press, change, writes, dispose } = await workspace();
  try {
    await press('Ask Geni');
    await press('Choose skill'); await press('Get updates');
    expect(button('Open session Release notes')?.props.accessibilityHint).toContain('Draft release notes are ready.');
    expect(query).toHaveBeenCalledWith('work', expect.objectContaining({op:'ask',prompt:expect.objectContaining({intent:'updates'})}));
    expect(button('Geni settings')).toBeUndefined();
    expect(writes()).toEqual([]);
    await press('Choose skill'); await press('Review decisions');
    await press('Review request');
    await press('Answer');
    await change('Your answer', 'Use the beta channel');
    expect(writes()).toEqual([]);
    await press('Send answer');
    expect(writes()).toEqual([{op: 'session', decision: { action: 'reply', id: 'session', version: 'v1', text: 'Use the beta channel', request: 'prompt' }}]);
    await press('Ask Geni'); await press('Choose skill'); await press('Assistant settings');
    expect(button('Tasks')?.props.accessibilityState.selected).toBe(true);
    await press('My skills');
    await press('New skill');
    await change('Name', 'Morning triage');
    await change('Instructions', 'List urgent decisions in {input}');
    await press('Save skill');
    await press('Ask Geni');
    await change('Ask Geni a question', '/mor');
    await press('Morning triage');
    await change('Ask Geni a question', '/morning-triage Notes');
    await press('Send to Geni');
    expect(query).toHaveBeenCalledWith('work', expect.objectContaining({op: 'ask', prompt: expect.objectContaining({skill: 'custom'})}));
  } finally { await dispose(); }
});

test('agent calendars show the managing profile, allow a read-only check and stay out of invitation destinations',async () => {
  const {views,press,button,writes,labels,dispose} = await workspace();
  try {
    const id = 'agent-000000000000000000000048' as const;
    views.work.calendars.unshift({id,connected:true,configured:true,account:'Work Codex · Studio',
      agent:{worker:'local/codex',checking:false,automatic:true,canSchedule:true,profileVerified:true}});
    await press('Meetings');
    expect(labels()).toContain('Some meetings may be missing. Review calendar sync.');
    expect(labels()).not.toContain('No meetings on this day.');
    await press('Manage calendars');
    expect(labels()).toContain('Work Codex · Studio');
    expect(labels()).toContain('Read only · Every 30 minutes');
    expect(button('Disconnect')).toBeUndefined();
    await press('Check now');
    expect(writes()).toEqual([{op:'sync',calendar:id}]);
    await press('Done');
    await press('New meeting');
    expect(button('Agent calendar')).toBeUndefined();
    expect(button('Google Calendar')).toBeDefined();
  } finally { await dispose(); }
});

test('the Meetings tab searches calendar events, reviews agent and Inbox summaries, and keeps chat inline', async () => {
  const {views,query,press,button,field,change,writes,labels,dispose,headings} = await workspace();
  try {
    const v = views.work;
    v.team = [{id:'mail',role:'email',worker:'local/codex',scope:'scope1',
      billing:'subscription',auto:false,connector:'existing'}];
    v.workers[0].profile = 'Work';
    Object.assign(v.runs[0],{teamId:'mail',worker:'local/codex',reviewedService:true});
    v.events.push({id:'weekly',title:'Weekly planning',calendar:'local',version:1,minutes:30,guests:[],
      start:now+1800000,sources:[]});
    await press('Meetings');
    await press('Next week');
    expect(button('Weekly planning')).toBeUndefined();
    await press('Search meetings');
    await change('Search meetings','Weekly');
    await press('Weekly planning');
    expect(field('Message Geni about this meeting')).toBeDefined();
    await change('Message Geni about this meeting','add sources');
    await press('Send to Geni');
    await press('Release notes');
    await press('Email · Work');
    expect(labels().join(' ')).toContain('Togle · Work laptop');
    expect(labels().join(' ')).not.toContain('Togle · This device');
    await press('Review selection');
    expect(labels().join(' ')).toContain('Preparing a draft');
    expect(labels().join(' ')).toContain('Budget approval');
    expect(labels().join(' ')).not.toContain('I will review the estimate.');
    expect(writes()).toHaveLength(0);
    await press('Prepare from sources');
    expect(writes()[0]).toMatchObject({op:'sources',id:'weekly',version:1,ids:['session'],reports:['report/mail'],
      reviewed:[{id:'session',version:'v1'},{id:'report/mail',version:'brief'}]});
    expect(query).toHaveBeenCalledWith('work',expect.objectContaining({op:'ask',
      prompt:expect.objectContaining({mode:'meeting',event:'weekly',brief:true})}));
    expect(button('Back to meetings')).toBeDefined();
    await change('Message Geni about this meeting','What is at risk?');
    await press('Send to Geni');
    expect(field('Message Geni about this meeting')?.props.value).toBe('');
    expect(headings()).toContain('What is at risk?');
    expect(headings()).not.toContain('The draft is waiting.');
    expect(query).toHaveBeenCalledWith('work',expect.objectContaining({op:'ask',
      prompt:expect.objectContaining({mode:'meeting',event:'weekly',text:'What is at risk?'})}));
    expect(button('Open session')).toBeDefined();
    expect(writes()).toHaveLength(1);
    expect(button('Start notes')).toBeUndefined();
  } finally {await dispose();}
});

test('phone invitation changes keep guest addresses with their calendar, and a cancellation needs review',async () => {
  const {views,press,button,field,change,writes,labels,dispose} = await workspace();
  try {
    const v = views.work;
    v.calendars[1].connected = true;
    await press('Meetings');
    await press('New meeting');
    await change('Meeting title','Review build');
    await change('Guests','dev@example.test');
    await press('Outlook Calendar');
    expect(field('Guests')?.props.value).toBe('');
    await press('Google Calendar');
    expect(field('Guests')?.props.value).toBe('dev@example.test');
    await press('Review invitations');
    expect(writes()).toHaveLength(0);
    await press('Send invitations');
    expect(writes()[0]).toMatchObject({op:'save-event',notifyGuests:true,draft:{title:'Review build',calendar:'google',guests:['dev@example.test']}});
    expect(button('Back to meetings')).toBeDefined();
    await press('Edit');
    await press('Cancel meeting');
    expect(labels().join(' ')).toContain('Send cancellation to dev@example.test');
    expect(writes()).toHaveLength(1);
    await press('Confirm cancellation');
    expect(writes()[1]).toMatchObject({op:'cancel-event',id:'evt',version:1,notifyGuests:true});
  } finally {await dispose();}
});

test('live meeting details are desktop-only. A phone can see an explicitly shared recap and follow-ups',async () => {
  const {views,query,press,button,field,labels,dispose} = await workspace();
  try {
    const v = views.work;
    v.events = [
      {id:'weekly',title:'Weekly planning',calendar:'local',version:1,minutes:30,guests:[],live:true,start:now,sources:[]},
      {id:'last',title:'Release sync',calendar:'local',version:2,minutes:30,guests:[],past:true,start:now-86400000,
        sources:[],recap:{text:'Ship the mobile update tomorrow.',at:now-60000}},
    ];
    v.work = {inbox:[],links:[],suggestions:[{id:'action',event:'last',text:'Run the smoke tests'}]};
    await press('Meetings');
    await press('Weekly planning');
    expect(labels().join(' ')).toContain('Open Togle on Work laptop');
    expect(button('Edit')).toBeUndefined();
    expect(field('Message Geni about this meeting')).toBeUndefined();
    await press('Back to meetings');
    await press('Release sync');
    expect(labels().join(' ')).toContain('Ship the mobile update tomorrow.');
    expect(labels().join(' ')).toContain('Run the smoke tests');
    expect(query.mock.calls.flatMap(([,q])=>q.op==='history' && q.call?[q.call]:[])).toEqual([]);
  } finally {await dispose();}
});

test('prepares a shared brief and reviews invitations without any live meeting controls or feed', async () => {
  const { query, button, press, change, writes, dispose } = await workspace();
  try {
    await press('Ask Geni');
    await change('Ask Geni a question','/prepare');
    await press('Send to Geni');
    expect(button('Suggest reply')).toBeUndefined();
    expect(button('Start recording')).toBeUndefined();
    await change('Meeting title', 'Planning');
    await press('Choose sessions');
    await press('Add sources');
    await press('Release notes');
    await press('Review selection');
    await press('Prepare from sources');
    expect(writes().at(-1)).toMatchObject({op: 'sources', ids: ['session'], version: 1});
    expect(query).toHaveBeenCalledWith('work', expect.objectContaining({op: 'ask', prompt: expect.objectContaining({event: 'evt', mode: 'meeting'})}));
    await press('Back to meetings');
    await press('Planning');
    await press('Schedule');
    await press('Google Calendar');
    await change('Guests', 'participant@example.test');
    await press('Review invitations');
    expect(writes()).toHaveLength(2);
    await press('Send invitations');
    expect(writes().at(-1)).toMatchObject({
      op: 'save-event', notifyGuests: true, version: 2,
      draft: {title: 'Planning', calendar: 'google', guests: ['participant@example.test'], start: now + 900000},
    });
    expect(query.mock.calls.flatMap(([, q]) => q.op === 'ask' ? [q.prompt.live, q.prompt.image] : []).filter(Boolean)).toEqual([]);
  } finally { await dispose(); }
});

test('a low allowance offers a reviewed check before a linked meeting without contacting a worker', async () => {
  const { press, writes, views, labels, dispose, button } = await workspace();
  try {
    views.work.events = [{ id: 'event', title: 'Release review', start: now + 3_600_000, minutes: 30, sources: ['session'],
      calendar: 'local', guests: [], version: 1 }];
    views.work.insights = [{ id: 'budget', kind: 'capacity', title: 'Work plan · 6% left', detail: 'Use the laptop.',
      priority: 1, sources: [], proposal: {kind: 'call', call: {kind: 'release', target: 'local/codex', timing: 'now', sources: []}} }];
    await press('Ask Geni');
    await press('Choose skill'); await press('Review decisions');
    await press('Review delegation');
    expect(button('Run check')?.props.disabled).toBe(true);
    await press('Back');
    await press('Check 15 min before Release review');
    expect(labels()).toContain('Schedule a job');
    expect(labels().join(' ')).toContain('Release review');
    expect(writes()).toEqual([]);
    await press('Schedule job');
    expect(writes()).toEqual([expect.objectContaining({ op: 'call', call: expect.objectContaining({
      kind: 'release', timing: 'once', when: now + 45 * 60_000, target: 'local/codex',
      event: 'event', sources: ['session'], sourceVersions: {session: 'v1'}, scopes: {'local/codex': 'scope1'},
    }) })]);
  } finally { dispose(); }
});

test('schedules a weekday call on the reviewed worker and moves a finding into local To-do only', async () => {
  const { press, writes, dispose } = await workspace();
  try {
    await press('Ask Geni');
    await press('Choose skill');
    await press('Check usage');
    await press('Delegate a check');
    await press('Release notes');
    await press('Weekdays');
    await press('Schedule job');
    expect(writes().at(-1)).toMatchObject({
      op: 'call', call: {kind: 'release', timing: 'weekdays', candidates: ['local/codex'],
        scopes: {'local/codex': 'scope1'}, sourceVersions: {session: 'v1'}},
    });
    await press('Tasks'); await press('Scheduled');
    await press('Work briefing');
    await press('Edit draft');
    await press('Add task');
    await press('Add task');
    expect(mockWrite).toHaveBeenCalledWith('personal-todos-v1', [expect.objectContaining({title: 'Budget approval · Reply by noon'})]);
    expect(writes()).toHaveLength(1);
  } finally { await dispose(); }
});

test('shows the selected desktop’s count without opening a chat and removes it when access is lost', async () => {
  const {button, phone, query, emit, dispose} = await workspace();
  try {
    expect(button('Tasks')?.props.accessibilityState.selected).toBe(true);
    expect(query.mock.calls.map(([,request]) => request.op)).toEqual(['snapshot']);
    query.mockClear();
    expect(button('Add device')).toBeDefined();
    const host = phone.devices[0];
    await Renderer.act(async () => {
      emit({...phone, devices: [{...host, geni: {allowed: true, revision: 3, badge: {status: 'online', count: 2}}}]});
    });
    expect(button('Ask Geni')?.props.accessibilityHint).toBe('online, 2 to review');
    expect(query).not.toHaveBeenCalled();
    await Renderer.act(async () => {
      emit({...phone, devices: [{...host, geni: {allowed: false, revision: 4}}]});
    });
    expect(button('Ask Geni')?.props.accessibilityHint).toBe('offline');
    expect(query).not.toHaveBeenCalled();
  } finally { await dispose(); }
});

test('the first manager is remembered and an older activity opens its native session across multiple pages', async () => {
  const { button, press, dispose, emit, phone, more } = await workspace();
  const desktop = phone.devices[0];
  const original = desktop.tasks[0];
  let tasks = [{...original, key: 'other'}];
  const publish = (earlier: boolean) => emit({...phone, devices: [{...desktop, moreSessions: earlier ? true : undefined, tasks}]});
  try {
    await Renderer.act(async () => { publish(true); });
    await press('Ask Geni');
    expect(mockWrite).toHaveBeenCalledWith('geni-desktop-v1', 'work');
    await press('Choose skill'); await press('Activity');
    await press('Open session');
    expect(more).toHaveBeenCalledWith('work');
    expect(more).toHaveBeenCalledTimes(1);
    await Renderer.act(async () => { publish(true); });
    expect(more).toHaveBeenCalledTimes(1);
    tasks = [...tasks, {...original, key: 'older'}];
    await Renderer.act(async () => { publish(true); });
    expect(more).toHaveBeenCalledTimes(2);
    tasks = [...tasks, original];
    await Renderer.act(async () => { publish(false); });
    expect(button('Agents')?.props.accessibilityState.selected).toBe(true);
    expect(button('Back to Agents')).toBeDefined();
  } finally { await dispose(); }
})

test('edits the desktop’s preferences, pauses learning and discards drafts when changing workspaces on the same desktop', async () => {
  const { views, button, press, field, change, writes, dispose } = await workspace();
  views.work.memory = {enabled: true, notes: [], habits: [], meetings: {}, priorities: [], favoriteSkills: []};
  views.work.spaces = [
    {id: 'work', name: 'Work', current: true, status: 'online', count: 1},
    {id: 'home', name: 'Personal', status: 'online', count: 0},
  ];
  try {
    await press('Ask Geni');
    expect(button('Choose workspace, Work')).toBeDefined();
    await change('Ask Geni a question', '/remember Lead with blockers.');
    await press('Send to Geni');
    expect(field('What should Geni remember?')?.props.value).toBe('Lead with blockers.');
    await press('Save preference');
    await press('Ask Geni'); await press('Choose skill'); await press('Assistant settings');
    await press('What Geni remembers');
    await press('Pause learning');
    expect(button('Resume learning')).toBeDefined();
    await press('Forget');
    await press('Ask Geni');
    await change('Ask Geni a question', 'Company draft');
    await press('Choose skill'); await press('Assistant settings');
    await press('Geni workspaces');
    await press('Personal');
    await press('Ask Geni');
    expect(field('Ask Geni a question')?.props.value).toBe('');
    expect(button('Choose workspace, Personal')?.props.accessibilityHint).toContain('1 to review');
    await press('Choose workspace, Personal');
    expect(button('Work')).toBeDefined();
    expect(writes()).toEqual([
      {op: 'preference', text: 'Lead with blockers.', area: 'agents'},
      {op: 'learn', enabled: false}, {op: 'forget', id: 'preference', version: 1}, {op: 'space-switch', id: 'home'},
    ]);
  } finally { await dispose(); }
});
