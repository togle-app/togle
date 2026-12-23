import React, { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Animated,
  BackHandler,
  Easing,
  Keyboard,
  Platform,
  Pressable,
  ScrollView,
  Share,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native';
import type { TerminalSize } from '../../src/shared/remote-terminal';
import { deviceStore, tokenFor, type Plan } from './account';
import { canUsePhoneChat } from '../device-core/task-summaries';
import type { TerminalViewer } from '../device-core/terminal-watch';
import { Agents } from './Agents';
import { remoteTaskKey } from '../../src/shared/reach';
import { openUpdates, type WorkDestination } from '../../src/shared/work';
import { ConnectDesktop, WorkProvider } from './Work';
import { Inbox } from './Inbox';
import { EMPTY_DRAFT, QueuedReplies, type ChatDraft, type ChangeDraft } from './ChatDock';
import type { Answer } from './ChatThread';
import { config } from './config.generated';
import {
  createPhoneClient,
  type Device,
  type PhoneChatAction,
  type PhoneClient,
  type PhoneReply,
  type PhoneState,
  type QueuedRemoteReply,
  type Task,
} from './device-client';
import { Icon } from './icons';
import { destination } from '../../src/shared/geni-destination';
import { GeniTab, PhoneWork, type DesktopLink } from './geni/GeniTab';
import { GeniMark, type Status } from './geni/Common';
import { LiveTerminal } from './LiveTerminal';
import { PairingScanner } from './PairingScanner';
import { refreshWhileVisible } from './refresh';
import { shareReads } from './report-reads';
import { arriving, leaving, motion, passing, useStill } from './motion';
import {
  keepReport,
  reportKey,
  type KeptReports,
  type LoadReport,
} from './ReportUsage';
import type { SentMessage } from './sent';
import { Session, type ChangeSent } from './Session';
import { canShowTerminals } from './terminal';
import { Todo, type TodoActions } from './Todo';
import type { WaitingItem } from './TaskList';
import { taskBadges } from '../../src/shared/task-list';
import type { TodoItem } from '../../src/shared/todo';
import { useTaskRecords } from './SessionRows';
import {
  Block,
  Button,
  ErrorMessage,
  Sheet,
  useGutter,
  useInsets,
  useKeyboardSpace,
  useTheme,
} from './ui';

type Tab = 'Tasks' | 'Agents' | 'Inbox' | 'Meetings' | 'Ask Geni';
type PairingAction = 'join' | 'paste';
type Selection = { host: string; task: string; title: string; agent: string };
const sessionKey = (host: string, task: string) => JSON.stringify([host, task]);
const EMPTY_ANSWERS: Answer[] = [];
const EMPTY_SENT: SentMessage[] = [];
const EMPTY_DEVICES: Device[] = [];
const EMPTY_QUEUED: QueuedRemoteReply[] = [];
const PRO_REQUIRED = 'Togle Pro is required to connect your devices.';
const AgentsPage = memo(Agents);
const TodoPage = memo(Todo);

function withoutSessions<T>(values: Record<string, T>, removed: Set<string>) {
  if (!Object.keys(values).some(key => removed.has(key))) return values;
  const next = { ...values };
  for (const key of removed) delete next[key];
  return next;
}

/**
 * What a computer no longer shares is not kept on the phone: a report goes when its computer stops sharing reports or
 * no longer lists the session, and all of a computer's reports go with the computer. An offline computer's stay.
 */
function prune<T>(kept: Map<string, T>, devices: Device[], onUnconfirmed?: (value: T, key: string) => void) {
  for (const [key, value] of kept) {
    const [device, session] = JSON.parse(key) as [string, string];
    const host = devices.find(item => item.device === device);
    const unconfirmed = host && (!host.online || host.tasksPending);
    const shared =
      host &&
      (unconfirmed ||
        (host.phoneReports === true &&
          (session ? host.tasks.some(task => task.key === session && (task.mine || task.canRead === true))
            : host.agentUsage !== false)));
    if (!shared) kept.delete(key);
    else if (unconfirmed) onUnconfirmed?.(value, key);
  }
}

function questionIn(task: Task) {
  if (!task.mine) return;
  return task.pending.find(
    request =>
      request.kind === 'question' &&
      request.question &&
      request.choices?.length,
  );
}

export function Workspace({
  userId,
  email,
  plan,
  planError,
  onRetryPlan,
  header,
  openAccount,
  openSettings,
}: {
  userId: string;
  email: string;
  plan?: Plan;
  planError?: string;
  onRetryPlan?(): void;
  header?: React.ReactNode;
  openAccount?(): void;
  openSettings?(): void;
}) {
  const { s, colors } = useTheme();
  const insets = useInsets();
  const [tab, setTab] = useState<Tab>('Tasks');
  const [desktop, setDesktop] = useState<DesktopLink>();
  const work = React.useSyncExternalStore(desktop?.client.subscribe ?? (() => () => {}), () => desktop?.client.page);
  const target = work && destination(work);
  const [where,setWhere] = useState<WorkDestination>();
  const context = React.useSyncExternalStore(desktop?.client.subscribe ?? (() => () => {}), () => desktop?.client.get().view?.context);
  const inboxCount = React.useSyncExternalStore(desktop?.client.subscribe ?? (() => () => {}), () =>
    desktop?.client.get().offline ? 0 : openUpdates(desktop?.client.get().view));
  useEffect(() => setWhere(undefined),[context,desktop?.device]);
  const actionTab = target === 'meetings' ? 'Meetings' : target === 'agents' ? 'Agents' : 'Tasks';
  const detail = !!target && tab === actionTab && work?.page !== 'calls';
  useEffect(() => {
    if (target) {
      Keyboard.dismiss();
      if (actionTab !== 'Meetings') setSelected(undefined);
      setTab(actionTab);
    }
  }, [work, target, actionTab]);
  const asking = React.useSyncExternalStore(desktop?.client.subscribe ?? (() => () => {}), () => desktop?.client.get().pending?.id);
  // A new prompt can navigate once. Leaving the tab while it waits should stick.
  const showPrompt = React.useEffectEvent(() => {
    if (!(tab === 'Meetings' && desktop?.client.get().mode === 'meeting' && !detail)) setTab('Ask Geni');
  });
  useEffect(() => { if (asking) showPrompt(); }, [asking]);
  const [geniStatus, setGeniStatus] = useState<Status>('offline');
  const [geniCount, setGeniCount] = useState(0);
  const [geniName, setGeniName] = useState('Geni');
  const badge = useCallback((status: Status, count: number) => {
    setGeniStatus(status);
    setGeniCount(count);
  }, []);
  const todos = useRef<TodoActions>(null);
  const [phone, setPhone] = useState<PhoneState>();
  const [linkError, setLinkError] = useState('');
  const [retry, setRetry] = useState(0);
  const [pairingAction, setPairingAction] = useState<PairingAction | 'scan'>();
  const [showPaste, setShowPaste] = useState(false);
  const [invitation, setInvitation] = useState('');
  const [selected, setSelected] = useState<Selection>();
  // The session that was just closed: it stays drawn while it moves off the screen.
  const [closing, setClosing] = useState<Selection>();
  // The selected terminal belongs to a session. Other tabs keep their scroll and draft.
  const [terminalKey, setTerminalKey] = useState<string>();
  const [terminalTabs, setTerminalTabs] = useState<Record<string, string>>({});
  const [answers, setAnswers] = useState<Record<string, Answer[]>>({});
  const [drafts, setDrafts] = useState<Record<string, ChatDraft>>({});
  const [sent, setSent] = useState<Record<string, SentMessage[]>>({});
  // Conversations and usage read before, so that a place opens filled and is read again behind what it shows.
  const kept = useRef<KeptReports>(new Map()).current;
  const prefetches = useRef(new Map<string, symbol>()).current;
  const grants = useRef(new Map<string, symbol>()).current;
  const inFlight = useRef(new Map<string, symbol>());
  const pairingClient = useRef<PhoneClient | null>(null);
  const client = useRef<PhoneClient | null>(null);
  const permitted = plan === 'pro' || plan === 'trial' || plan === 'beta';
  const connected =
    permitted &&
    phone?.standing === 'member' &&
    phone.link === 'member' &&
    phone.connection === 'on';
  const accessBlocked = phone?.link === 'refused' || phone?.connection === 'needs-pro' || phone?.connection === 'off';
  const devices = permitted && !accessBlocked ? phone?.devices ?? EMPTY_DEVICES : EMPTY_DEVICES;
  const queuedReplies = permitted && !accessBlocked && !phone?.needsInvitation ? phone?.queuedReplies ?? EMPTY_QUEUED : EMPTY_QUEUED;
  const replyConfirmations = permitted && !accessBlocked && !phone?.needsInvitation ? phone?.replyConfirmations : undefined;
  const waiting = useMemo(() => {
    const items: WaitingItem[] = [];
    if (!connected) return items;
    for (const host of devices) {
      if (!host.online || host.tasksPending || host.updateRequired || !host.canAct) continue;
      for (const task of host.tasks) {
        if (!task.mine) continue;
        const question = questionIn(task);
        if (question) {
          const previous = answers[sessionKey(host.device, task.key)];
          if (previous?.some(answer => answer.phase !== 'failed' && answer.request === question.id)) continue;
          items.push({host,task,request:question,reply:true});
        } else if (task.state === 'waiting') {
          // Approvals and terminal prompts still need review in the session.
          items.push({host,task,request:task.pending[0],reply:false});
        }
      }
    }
    return items;
  }, [connected, devices, answers]);

  const linked = desktop && devices.some(d => d.device === desktop.device && d.online && d.geni?.allowed && !d.updateRequired);
  const snapshot = React.useSyncExternalStore(desktop?.client.subscribe ?? (()=>()=>{}),()=>
    linked && !desktop?.client.get().offline ? desktop?.client.get().view : undefined);
  const [assignments,setAssignments] = useState<TodoItem[]>([]);
  const records = useTaskRecords(devices,connected,snapshot,desktop?.device,assignments);
  const saved = useRef(records);
  saved.current = records;
  const counts = taskBadges(waiting.filter(item=>!item.task.background).map(({host,task})=>remoteTaskKey(host.device,task.key)),
    records.map(row=>row.item),snapshot?.work?.links,desktop?.device);
  const drawn = selected ?? closing;
  const review = drawn && records.find(row=>row.link===remoteTaskKey(drawn.host,drawn.task));
  const host = drawn && devices.find(device => device.device === drawn.host);
  const task = host?.tasks.find(item => item.key === drawn?.task);
  const request = task && questionIn(task);
  const key = drawn && sessionKey(drawn.host, drawn.task);
  const grant = key ? grants.get(key) : undefined;
  const sessionAnswers = (key && answers[key]) || EMPTY_ANSWERS;
  const sessionTab = tab === 'Tasks' || tab === 'Agents';
  const activeSession = sessionTab && !!selected && !!host && (tab==='Agents' || !!review);
  // Losing a task link cannot expose a session in the Tasks tab.
  const visibleSession = !!drawn && !!host && (tab!=='Tasks' || !!review);
  const taskHome = sessionTab && !activeSession && !detail;
  const browsing = taskHome && tab === 'Tasks';
  const managing = taskHome && tab === 'Agents';
  const showsTerminal = activeSession && tab === 'Agents';
  const hasTerminal = !!task?.remoteTerminal && canShowTerminals();
  const mountedTerminal = activeSession && hasTerminal && (showsTerminal || terminalKey === key);
  useEffect(() => {
    if (showsTerminal && hasTerminal) setTerminalKey(key);
  }, [showsTerminal,hasTerminal,key]);
  const openAgent = () => {
    Keyboard.dismiss();
    if (task?.state==='waiting' && !task.pending.length) selectTerminal(task.key);
    setTab('Agents');
  };
  const canReply = connected && !!host?.canAct;
  // A page joins the read its press started. Overlapping reads depend on the host's report queue support.
  const loadReport = useMemo<LoadReport>(
    () => Object.assign(
      shareReads(
        async (device, query) => {
          const current = client.current;
          if (!current) throw new Error('The device connection is closed.');
          const recent = query.kind === 'session' && query.view === 'chat' && !query.older
            ? kept.get(reportKey(device, query.task))?.report : undefined;
          return recent?.kind === 'session' && recent.history?.cursor
            ? current.readReport(device, query, recent)
            : current.readReport(device, query);
        },
        device => client.current?.queuesReports?.(device) === true,
      ),
      { follow: (...args: Parameters<NonNullable<LoadReport['follow']>>) => client.current?.followChat?.(...args) },
    ),
    [kept],
  );

  const loadMoreSessions = useCallback(async (device: string) => {
    await client.current?.loadMoreSessions?.(device);
  }, []);

  useEffect(() => {
    // Only this client's authorized snapshots can seed an offline view. A fresh
    // authoritative list replaces it, including an empty list or a removed peer.
    const lastShared = new Map<string, Device>();
    function clearSessions() {
      grants.clear();
      lastShared.clear();
      setTerminalTabs({});
      setTerminalKey(undefined);
      inFlight.current.clear();
      setSelected(undefined);
      setClosing(undefined);
      setAnswers({});
      setDrafts({});
      setSent({});
    }
    clearSessions();
    setPhone(undefined);
    if (!permitted || !config.relay) return;
    setPairingAction(undefined);
    setShowPaste(false);
    setInvitation('');
    let active = true;
    const phoneClient = createPhoneClient({
      relay: config.relay,
      userId,
      name: Platform.OS === 'ios' ? 'iPhone' : 'Android phone',
      email,
      accessToken: () => tokenFor(userId),
      store: deviceStore(userId),
      onChange: state => {
        if (!active) return;
        if (state.standing !== 'member' || state.needsInvitation || state.link === 'refused' || state.connection === 'needs-pro' || state.connection === 'off') {
          setPhone({ ...state, devices: [] });
          kept.clear();
          prefetches.clear();
          clearSessions();
          return;
        }
        const removed = new Set(grants.keys());
        const nextDevices = state.devices.map(device => {
          const previous = lastShared.get(device.device);
          const fresh = state.link === 'member' && state.connection === 'on' && device.online && !device.tasksPending;
          const tasks = fresh ? device.tasks : previous?.tasks ?? [];
          const reportsWithdrawn = previous?.phoneReports === true && device.phoneReports !== true;
          const previouslyOwned = new Set(previous?.tasks.filter(item => item.mine).map(item => item.key));
          for (const item of tasks) {
            const place = sessionKey(device.device, item.key);
            const withdrawn = fresh && (reportsWithdrawn || (!item.mine && previouslyOwned.has(item.key)));
            if (!withdrawn) removed.delete(place);
            if (fresh && (withdrawn || !grants.has(place))) grants.set(place, Symbol());
          }
          if (fresh) {
            lastShared.set(device.device, device);
            return device;
          }
          const online = device.online && state.link === 'member' && state.connection === 'on';
          return { ...device, online, canAct: false, phoneReports: false, tasks };
        });
        for (const id of lastShared.keys()) {
          if (!state.devices.some(device => device.device === id)) lastShared.delete(id);
        }
        if (removed.size) {
          const stillListed = new Set(nextDevices.flatMap(device => device.tasks.map(t => sessionKey(device.device, t.key))));
          for (const place of removed) {
            if (!stillListed.has(place)) grants.delete(place);
            inFlight.current.delete(place);
          }
          const keep = (value?: Selection) => value && removed.has(sessionKey(value.host, value.task)) ? undefined : value;
          setSelected(keep);
          setClosing(keep);
          setDrafts(values => withoutSessions(values, removed));
          setSent(values => withoutSessions(values, removed));
          setAnswers(values => withoutSessions(values, removed));
        }
        // The host decides which shells still belong to this session.
        const sessions = new Map(nextDevices.flatMap(d => d.tasks.filter(t => t.mine && t.remoteTerminal && !t.background)
          .map(t => [sessionKey(d.device, t.key), t] as const)));
        setTerminalKey(open => open && (removed.has(open) || !sessions.has(open)) ? undefined : open);
        setTerminalTabs(values => {
          const keptTabs = Object.entries(values).filter(([id, pane]) => !removed.has(id) && sessions.get(id)?.panes?.keys.includes(pane));
          return keptTabs.length === Object.keys(values).length ? values : Object.fromEntries(keptTabs);
        });
        prune(kept, nextDevices, cached => { cached.lastRead = undefined; });
        prune(prefetches, nextDevices, (_pending, place) => { prefetches.delete(place); });
        setPhone({ ...state, devices: nextDevices });
        setInvitation('');
        setShowPaste(false);
      },
    });
    client.current = phoneClient;
    phoneClient.ready.catch(() => {
      if (active)
        setLinkError('Could not open the device connection on this phone.');
    });
    return () => {
      active = false;
      client.current = null;
      if (pairingClient.current === phoneClient) pairingClient.current = null;
      phoneClient.close();
      kept.clear();
      prefetches.clear();
      grants.clear();
    };
  }, [email, userId, permitted, retry, kept, prefetches, grants]);

  // Hosts push session changes. Check again after suspension or a missed push without touching the current page.
  useEffect(() => {
    if (!connected) return;
    const current = client.current;
    if (!current?.refreshSessions) return;
    return refreshWhileVisible(scheduled => current.refreshSessions?.(scheduled), 60_000, false).stop;
  }, [connected, userId, retry]);

  useEffect(() => {
    // Over a terminal, Back closes the terminal.
    if (!activeSession || (showsTerminal && hasTerminal)) return;
    const listener = BackHandler.addEventListener('hardwareBackPress', () => {
      setClosing(selected);
      setSelected(undefined);
      return true;
    });
    return () => listener.remove();
  }, [activeSession, showsTerminal, hasTerminal, selected]);

  // Back to the list at the press; the page keeps its place on the screen for the moment it takes to move away.
  function closeSession() {
    setClosing(selected);
    setSelected(undefined);
  }

  const closePaste = useCallback(() => {
    Keyboard.dismiss();
    setShowPaste(false);
    setInvitation('');
    setLinkError('');
  }, []);
  const cancelPair = useCallback(() => {
    client.current?.cancelPair();
    setLinkError('');
  }, []);
  useEffect(() => {
    if (!permitted || (!taskHome && tab !== 'Ask Geni') || (phone?.standing === 'member' && !phone.needsInvitation)) return;
    if (!showPaste && !phone?.invitation) return;
    const listener = BackHandler.addEventListener('hardwareBackPress', () => {
      if (phone?.invitation) cancelPair();
      else if (!pairingClient.current) closePaste();
      return true;
    });
    return () => listener.remove();
  }, [
    permitted,
    tab,
    taskHome,
    phone?.standing,
    phone?.needsInvitation,
    phone?.invitation,
    showPaste,
    closePaste,
    cancelPair,
  ]);

  function pasteInvitation() {
    setPairingAction(undefined);
    setLinkError('');
    setShowPaste(true);
  }

  async function startPairing(action: PairingAction, value = invitation) {
    const current = client.current;
    if (!current || phone?.invitation || pairingClient.current)
      return;
    pairingClient.current = current;
    setLinkError('');
    setPairingAction(action);
    try {
      await current.joinInvitation(value);
      if (current === client.current) {
        Keyboard.dismiss();
        setShowPaste(false);
        setInvitation('');
      }
    } catch (failure) {
      if (current !== client.current) return;
      setLinkError(
        failure instanceof Error
          ? failure.message
          : 'Could not pair this phone. Try again.',
      );
    } finally {
      if (pairingClient.current === current) pairingClient.current = null;
      if (current === client.current) setPairingAction(undefined);
    }
  }

  async function reply(index: number, after?: string) {
    const current = client.current;
    const choice = request?.choices?.[index];
    if (
      !current ||
      !selected ||
      !key ||
      !grant || grants.get(key) !== grant ||
      !canReply ||
      !request?.question ||
      choice === undefined ||
      inFlight.current.has(key) ||
      sessionAnswers.some(
        answer => answer.phase === 'sent' && answer.request === request.id,
      )
    )
      return;
    const receipt = {
      request: request.id,
      question: request.question,
      choice,
      at: Date.now(),
      after,
    };
    const record = (value: Answer) => {
      if (current === client.current && grants.get(key) === grant)
        setAnswers(state => ({
          ...state,
          [key]: [
            ...(state[key] ?? []).filter(
              answer => answer.request !== value.request,
            ),
            value,
          ].slice(-12),
        }));
    };
    inFlight.current.set(key, grant);
    record({ ...receipt, phase: 'sending' });
    try {
      await current.answer(selected.host, selected.task, request.id, index);
      record({ ...receipt, phase: 'sent' });
    } catch (failure) {
      record({
        ...receipt,
        phase: 'failed',
        error:
          failure instanceof Error
            ? failure.message
            : 'The computer did not accept your answer.',
      });
    } finally {
      if (inFlight.current.get(key) === grant) inFlight.current.delete(key);
    }
  }

  const changeDraft: ChangeDraft = useCallback(update => {
    if (!key || !grant || grants.get(key) !== grant) return;
    setDrafts(values => ({
      ...values,
      [key]: update(values[key] ?? EMPTY_DRAFT),
    }));
  }, [key, grant, grants]);

  const changeSent: ChangeSent = update => {
    if (!key || !grant || grants.get(key) !== grant) return;
    setSent(values => ({
      ...values,
      [key]: update(values[key] ?? EMPTY_SENT),
    }));
  };

  // Start an uncached conversation when its row is pressed or the user opens it from To-do.
  const peek = useCallback(
    (device: Device, next: Task) => {
      if (!device.online || device.phoneReports !== true || (device.chatFollow && client.current?.followChat) ||
        (!next.mine && next.canRead !== true)) return;
      const place = reportKey(device.device, next.key);
      if (kept.has(place) || prefetches.has(place)) return;
      const pendingRead = Symbol();
      const revision = next.updatedAt?.toString();
      prefetches.set(place, pendingRead);
      loadReport(device.device, {
        kind: 'session',
        task: next.key,
        view: 'chat',
      }).then(
        report => {
          if (prefetches.get(place) === pendingRead) keepReport(kept, place, report, revision);
        },
        () => {},
      ).finally(() => {
        if (prefetches.get(place) === pendingRead) prefetches.delete(place);
      });
    },
    [kept, loadReport, prefetches],
  );

  const openSession = useCallback((device: Device, next: Task, destination: 'Tasks' | 'Agents' = 'Tasks') => {
    peek(device, next);
    Keyboard.dismiss();
    setTerminalKey(undefined);
    setClosing(undefined);
    setSelected({
      host: device.device,
      task: next.key,
      title: next.title,
      agent: next.agent,
    });
    const assigned = saved.current.some(row=>row.link===remoteTaskKey(device.device,next.key));
    setTab(assigned ? destination : 'Agents');
  }, [peek]);

  const chatClient = client.current;
  const pictureClient = activeSession && connected && host?.phoneReports && grant ? chatClient : undefined;
  const loadPicture = useCallback(async (picture: string, signal: AbortSignal, maxBytes?: number) => {
    const current = () => !signal.aborted && pictureClient === client.current && !!key && grants.get(key) === grant;
    if (!selected || !pictureClient?.readPicture || !current()) return null;
    const result = await pictureClient.readPicture(selected.host, selected.task, picture, signal, maxBytes);
    return current() ? result : null;
  }, [pictureClient, selected, key, grants, grant]);
  const savedPane = key && terminalTabs[key];
  const pane = savedPane && task?.panes?.keys.includes(savedPane) ? savedPane : undefined;
  const watchTerminal = useCallback((size: TerminalSize, viewer: TerminalViewer) => {
    if (!selected || chatClient !== client.current || !key || !grant || grants.get(key) !== grant) return;
    return pane
      ? chatClient?.watchTerminal?.(selected.host, selected.task, size, viewer, pane)
      : chatClient?.watchTerminal?.(selected.host, selected.task, size, viewer);
  }, [chatClient, selected, pane, key, grant, grants]);
  function selectTerminal(id: string) {
    if (!key || !task || (id !== task.key && !task.panes?.keys.includes(id))) return;
    setTerminalTabs(values => ({ ...values, [key]: id }));
  }
  const canQueue = useMemo(() => phone?.standing === 'member' && !accessBlocked &&
    !!selected && !!grant && !!chatClient?.queueReply && chatClient.canQueueReply?.(selected.host, selected.task) === true,
  [phone, accessBlocked, selected, grant, chatClient]);
  const sessionQueue = drawn && queuedReplies.length
    ? queuedReplies.filter(entry => entry.device === drawn.host && entry.task === drawn.task) : EMPTY_QUEUED;
  async function chat(action: PhoneChatAction) {
    if (
      !chatClient || chatClient !== client.current || !selected ||
      !key || !grant || grants.get(key) !== grant || !canReply || !canUsePhoneChat(task, action)
    )
      throw new Error('Continue this conversation on its computer.');
    return chatClient.chat(selected.host, selected.task, action);
  }

  async function queueReply(message: PhoneReply) {
    if (!chatClient?.queueReply || chatClient !== client.current || !selected || !key || !grant || grants.get(key) !== grant)
      throw new Error('This session is unavailable.');
    await chatClient.queueReply(selected.host, selected.task, message);
  }

  async function cancelQueuedReply(entry: QueuedRemoteReply) {
    if (!chatClient?.cancelQueuedReply || chatClient !== client.current) throw new Error('The device connection is closed.');
    await chatClient.cancelQueuedReply(entry.device, entry.id);
  }

  const reconnect = () => {
    setPhone(undefined);
    setLinkError('');
    setPairingAction(undefined);
    setInvitation('');
    setShowPaste(false);
    setRetry(value => value + 1);
  };
  const notice = !plan ? (
    planError ? (
      <Block>
        <ErrorMessage message={planError} />
        {onRetryPlan && <Button title="Try again" onPress={onRetryPlan} />}
      </Block>
    ) : <ActivityIndicator color={colors.accent} accessibilityLabel="Checking your Togle plan" />
  ) : !permitted ? (
    <Block>
      <Text style={s.text}>{PRO_REQUIRED}</Text>
    </Block>
  ) : !config.relay ? (
    <Block>
      <Text style={s.text}>
        Device connection is unavailable in this build.
      </Text>
    </Block>
  ) : !phone && !linkError ? (
    <ActivityIndicator
      color={colors.accent}
      accessibilityLabel="Opening device connection"
    />
  ) : phone?.standing !== 'member' || phone.needsInvitation ? (
    <Block>
      <Text accessibilityRole="header" style={s.h2}>
        {phone?.waitingForRecovery
          ? 'Reconnect this phone'
          : phone?.standing === 'removed' || phone?.needsInvitation
          ? 'Add this phone again'
          : 'Connect this phone'}
      </Text>
      <Text style={s.secondary} accessibilityLiveRegion="polite">
        {phone?.waitingForRecovery && !showPaste
          ? 'Open Settings → Devices on the replacement computer to approve this phone.'
          : phone?.invitation === 'waiting'
          ? 'Approve this phone on your computer.'
          : showPaste
          ? 'On your computer, choose Copy invitation below the QR code, then paste it here.'
          : 'On a paired device, open Togle and choose Add device. Scan its QR code or paste the invitation here.'}
      </Text>
      <ErrorMessage
        message={linkError || (!phone?.waitingForRecovery && phone?.problem) || ''}
      />
      {(phone?.link === 'refused' && !phone.needsInvitation) || !phone ? (
        <Button title="Try again" onPress={reconnect} />
      ) : phone.invitation ? (
        <Button
          title="Cancel pairing"
          disabled={phone.link === 'member'}
          onPress={cancelPair}
        />
      ) : phone.link === 'member' ? (
        <Button title="Try again" onPress={reconnect} />
      ) : showPaste ? (
        <>
          <Text style={s.label}>Pairing invitation</Text>
          <TextInput
            accessibilityLabel="Pairing invitation"
            style={s.field}
            value={invitation}
            onChangeText={value => {
              setInvitation(value);
              setLinkError('');
            }}
            autoFocus
            autoCapitalize="none"
            autoCorrect={false}
            autoComplete="off"
            returnKeyType="go"
            maxLength={1200}
            secureTextEntry
            editable={!pairingAction}
            onSubmitEditing={() => {
              if (invitation.trim()) startPairing('paste');
            }}
          />
          <Button
            title={pairingAction === 'paste' ? 'Connecting…' : 'Use invitation'}
            primary
            onPress={() => startPairing('paste')}
            disabled={!invitation.trim() || !!pairingAction}
          />
          <Button
            title="Back"
            link
            disabled={!!pairingAction}
            onPress={closePaste}
          />
        </>
      ) : (
        <>
          <Button
            title={pairingAction === 'join' ? 'Connecting…' : 'Scan QR code'}
            primary
            disabled={!!pairingAction}
            onPress={() => {
              setLinkError('');
              setPairingAction('scan');
            }}
          />
          <Button
            title="Paste invitation"
            disabled={!!pairingAction}
            onPress={pasteInvitation}
          />
          {pairingAction === 'scan' && (
            <PairingScanner
              onRead={value => startPairing('join', value)}
              onClose={() => setPairingAction(undefined)}
              onPaste={pasteInvitation}
            />
          )}
        </>
      )}
    </Block>
  ) : !connected ? (
    <Block>
      <Text style={s.text}>
        {phone.connection === 'off'
          ? 'Device connection is switched off for this account.'
          : phone.connection === 'needs-pro'
          ? PRO_REQUIRED
          : phone.link === 'refused'
          ? 'Could not connect this phone.'
          : 'Connecting to your devices…'}
      </Text>
      <ErrorMessage message={linkError || phone.problem || ''} />
      {phone.link === 'refused' && (
        <Button title="Try again" onPress={reconnect} />
      )}
    </Block>
  ) : !devices.length ? (
    <Block>
      <Text style={s.text}>No computers are paired with this phone.</Text>
    </Block>
  ) : null;

  function showTasks(next: 'devices' | 'list' = 'list') {
    desktop?.client.home();
    closeSession();
    setTab(next === 'devices' ? 'Agents' : 'Tasks');
  }
  const taskNotices = <>
    {managing && notice}
    {queuedReplies.length > 0 && managing && (
      <QueuedReplies replies={queuedReplies} onRemove={cancelQueuedReply}
        deviceName={device => devices.find(item => item.device === device)?.name} />
    )}
  </>;
  const tools = linked && desktop ? {link:desktop, openAccount, openSettings, openSession,
    agents:() => showTasks('devices'),
    todo:() => showTasks(),
    addTodo:(title:string) => !!todos.current?.add(title)} : undefined;
  function follow(next:WorkDestination) {
    Keyboard.dismiss();
    desktop?.client.home();
    setWhere(next);
    if (next.page === 'session') {
      const session = desktop?.client.get().view?.sessions.find(item => item.id === next.id);
      if (session) desktop?.open(session);
      return;
    }
    if (next.page === 'tasks') showTasks();
    else setTab(next.page === 'meeting' ? 'Meetings' : 'Inbox');
  }
  function ask(words?:string) {
    desktop?.client.home();
    if (desktop?.client.get().mode !== 'agents') desktop?.client.mode('agents');
    if (words && desktop && !desktop.client.get().draft) desktop.client.setDraft(words);
    setTab('Ask Geni');
  }
  return (
    <WorkProvider link={linked ? desktop : undefined} destination={where} follow={follow} ask={ask}>
    <View style={s.fill}>
      <View>
        {tab === 'Ask Geni' || activeSession ? <View style={{height: insets.top, backgroundColor: colors.surface}} /> : header}
      </View>
      <View style={s.grow}>
        <Pane active={managing} shift={activeSession && tab === 'Agents' ? -PAGE_SHIFT : 0}>
          <AgentsPage
            devices={devices}
            active={managing}
            loadReport={loadReport}
            loadMoreSessions={loadMoreSessions}
            action={phone?.canPairDevices && chatClient && !phone.needsInvitation && !accessBlocked && (
              <PairDevices state={phone} client={chatClient} active={managing} />
            )}
            notice={managing && taskNotices}
            hint={permitted ? 'Your computers and servers' : undefined}
            kept={kept}
            onPeek={peek}
            onOpen={(device, next) => openSession(device, next, 'Agents')}
          />
        </Pane>
        <Pane active={browsing} full shift={activeSession && tab === 'Tasks' ? -PAGE_SHIFT : 0}>
          <ListPage narrow tasks>
            <TodoPage actions={todos} userId={userId} onOpen={openSession}
              active={browsing} devices={devices} onPeek={peek}
              connection={browsing && permitted && phone && (phone.standing!=='member' || phone.needsInvitation) ? notice : null}
              records={records} onAssignments={setAssignments}/>
          </ListPage>
        </Pane>
        <Pane active={tab === 'Inbox'} full>
          {tab === 'Inbox' && <Inbox/>}
        </Pane>
        <Pane active={tab === 'Meetings' && !detail} full>
          {tab === 'Meetings' && !detail && (tools ? <PhoneWork {...tools} agenda/> : <View style={s.page}><ConnectDesktop feature="Meetings"/></View>)}
        </Pane>
        {detail && tools && <Pane active narrow>
          <PhoneWork {...tools} />
        </Pane>}
        <Pane active={tab === 'Ask Geni'} full>
          <GeniTab onLink={setDesktop} workTab={tab === 'Ask Geni' ? undefined : tab} key={userId} userId={userId} active={tab === 'Ask Geni'} devices={devices}
            connection={tab === 'Ask Geni' ? notice : null} pairing={showPaste || !!phone?.invitation || !!pairingAction}
            openAccount={openAccount} openSettings={openSettings}
            phone={connected && !phone?.needsInvitation ? chatClient ?? undefined : undefined} onStatus={badge} selectedName={geniName} onName={setGeniName}
            openSession={openSession} addTodo={text => !!todos.current?.add(text)}
            agents={() => showTasks('devices')} todo={() => showTasks()} />
        </Pane>
        {visibleSession && drawn && host && (
          <Pane
            key={key}
            active={activeSession}
            detail
            shift={sessionTab ? PAGE_SHIFT : 0}
            onGone={() => setClosing(now => (now === drawn ? undefined : now))}
          >
            <Session
              host={host}
              task={task}
              sessionKey={drawn.task}
              title={drawn.title}
              agent={drawn.agent}
              request={request}
              answers={sessionAnswers}
              canReply={canReply}
              active={activeSession}
              loadReport={loadReport}
              loadPicture={pictureClient?.readPicture ? loadPicture : undefined}
              onBack={closeSession}
              onReply={reply}
              draft={(key && drafts[key]) || EMPTY_DRAFT}
              changeDraft={changeDraft}
              sent={(key && sent[key]) || EMPTY_SENT}
              changeSent={changeSent}
              kept={kept}
              onChat={chat}
              queuedReplies={sessionQueue}
              confirmation={replyConfirmations?.find(entry => entry.device === drawn.host && entry.task === drawn.task)}
              onQueueReply={canQueue ? queueReply : undefined}
              onCancelReply={cancelQueuedReply}
              terminalShown={showsTerminal}
              terminal={mountedTerminal && task ? <LiveTerminal visible={showsTerminal}
                key={pane ?? task.key} host={host} task={task} agent={task.agent} watch={watchTerminal}
                navigation={{active: pane ?? task.key, onOpen: selectTerminal}}
                onDecide={canReply ? chat : undefined}
                onClose={closeSession}
              /> : showsTerminal && <View style={s.page}>
                <Text style={s.h2}>Terminal unavailable</Text>
                <Text style={s.secondary}>{!host.online ? 'Reconnect to ' + host.name + ' to see this terminal.'
                  : !canShowTerminals() ? 'Update Togle on this phone to use Terminal.'
                  : !task?.mine ? 'Continue this session on ' + host.name + ' to use its terminal.'
                  : 'On ' + host.name + ', check Terminal access for this phone and project in Settings → Devices.'}</Text>
              </View>}
              review={review ? {row:review,openAgent,markLocal:(id,done)=>todos.current?.done(id,done)} : undefined}
              onChatView={review ? ()=>setTab('Tasks') : undefined}
              onMakeTask={!review && task && !task.background ? ()=>{
                if (todos.current?.assign(host,task)) setTab('Tasks');
              } : undefined}
              onTerminal={task && hasTerminal ? openAgent : undefined}
            />
          </Pane>
        )}
      </View>
      <View
        style={[
          styles.tabBar,
          {
            backgroundColor: colors.surface,
            borderColor: colors.line,
            paddingBottom: insets.bottom,
          },
        ]}
      >
        <View accessibilityRole="tablist" style={styles.tabs}>
          {(['Tasks', 'Agents', 'Inbox', 'Meetings', 'Ask Geni'] as const).map(name => (
            <Pressable
              key={name}
              accessibilityRole="tab"
              accessibilityLabel={name === 'Ask Geni' ? 'Ask ' + geniName : name}
              accessibilityHint={name === 'Ask Geni' ? geniStatus + (geniCount ? ', ' + geniCount + ' to review' : '') : undefined}
              accessibilityState={{ selected: tab === name }}
              android_ripple={{
                color: colors.line,
                borderless: true,
                radius: 44,
              }}
              style={styles.tab}
              onPress={() => {
                Keyboard.dismiss();
                if ((name==='Tasks' || name==='Agents') && (tab===name || (name==='Tasks' && !review))) closeSession();
                desktop?.client.home();
                setWhere(name === 'Meetings' ? {page:'meeting'} : undefined);
                if (name === 'Ask Geni' && desktop?.client.get().mode !== 'agents') desktop?.client.mode('agents');
                setTab(name);
              }}
            >
              <View style={styles.tabIcon}>
                {tab === name && (
                  <View
                    pointerEvents="none"
                    style={[
                      StyleSheet.absoluteFill,
                      styles.tabHighlight,
                      { backgroundColor: colors.tint },
                    ]}
                  />
                )}
                {name === 'Ask Geni' ? <GeniMark status={geniStatus} compact /> : name === 'Tasks' ? (
                  <ChecklistIcon color={tab === name ? colors.accent : colors.muted}/>
                ) : (
                  <Icon
                    name={name === 'Agents' ? 'bot' : name === 'Inbox' ? 'inbox' : 'calendar'}
                    color={tab === name ? colors.accent : colors.muted}
                    size={19}
                  />
                )}
                {(name==='Tasks' && counts.waiting>0 || name==='Agents' && counts.agentWaiting>0) && (
                  <View style={[styles.geniBadge, {backgroundColor:colors.wait,borderColor:colors.surface}]}>
                    <Text style={[s.tiny,{color:colors.surface}]}>{(name==='Tasks'?counts.waiting:counts.agentWaiting)>9
                      ? '9+' : name==='Tasks'?counts.waiting:counts.agentWaiting}</Text>
                  </View>
                )}
                {name === 'Inbox' && linked && inboxCount > 0 && (
                  <View style={[styles.geniBadge, {backgroundColor:colors.accent,borderColor:colors.surface}]}>
                    <Text style={[s.tiny,{color:colors.surface}]}>{inboxCount > 9 ? '9+' : inboxCount}</Text>
                  </View>
                )}
                {name === 'Ask Geni' && tab !== name && geniCount > 0 && (
                  <View style={[styles.geniBadge, {backgroundColor: colors.accent, borderColor: colors.surface}]}>
                    <Text style={[s.tiny, {color: colors.surface}]}>{geniCount > 9 ? '9+' : geniCount}</Text>
                  </View>
                )}
              </View>
              <Text numberOfLines={1}
                style={[
                  s.tiny,
                  { color: tab === name ? colors.accent : colors.muted },
                ]}
              >
                {name === 'Ask Geni' ? 'Ask ' + geniName : name}
              </Text>
            </Pressable>
          ))}
        </View>
      </View>
    </View>
    </WorkProvider>
  );
}

function ChecklistIcon({color}: {color:string}) {
  return <View accessible={false} style={{width:20, height:19, justifyContent:'space-evenly'}}>
    <View style={{flexDirection:'row', alignItems:'center', justifyContent:'space-between'}}>
      <View style={{width:7,height:4,borderLeftWidth:1.6,borderBottomWidth:1.6,borderColor:color,transform:[{rotate:'-45deg'}]}}/>
      <View style={{width:10,height:1.6,borderRadius:1,backgroundColor:color}}/>
    </View>
    <View style={{flexDirection:'row', alignItems:'center', justifyContent:'space-between'}}>
      <View style={{width:6,height:6,borderRadius:3,borderWidth:1.5,borderColor:color}}/>
      <View style={{width:10,height:1.6,borderRadius:1,backgroundColor:color}}/>
    </View>
  </View>;
}

function PairDevices({ state, client, active }: { state: PhoneState; client: PhoneClient; active: boolean }) {
  const { s, colors } = useTheme();
  const [working, setWorking] = useState(false);
  const [error, setError] = useState('');
  const { adding, outgoingInvite: invite } = state;
  const disabled = working || state.link !== 'member' || state.connection !== 'on' || adding?.stage === 'adding';
  const run = async (action: () => Promise<unknown>) => {
    setWorking(true);
    setError('');
    try {
      await action();
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : 'Try creating a new invitation.');
    } finally {
      setWorking(false);
    }
  };
  if (!client.openInvite || !client.confirmAdd || !client.cancelAdd) return null;

  const review = adding?.stage === 'confirm' || adding?.stage === 'adding';
  const close = () => {
    if (adding?.stage === 'adding') return;
    setError('');
    client.cancelAdd!();
  };
  return (
    <>
      <Pressable accessibilityRole="button" accessibilityLabel="Add device" disabled={disabled}
        accessibilityState={{disabled}} style={({pressed}) => [styles.addDevice,
          {backgroundColor: pressed ? colors.raised : colors.tint}, disabled && styles.dim]}
        onPress={() => { run(client.openInvite!); }}>
        <Icon name="plus" color={colors.accent} size={17} />
        <Text style={[s.label, {color: colors.accent}]}>Add device</Text>
      </Pressable>
      <Sheet open={active && !!(review || invite || adding || error)} onClose={close}>
        <Text style={s.h2}>{adding?.stage === 'added' ? 'Device added' : 'Add device'}</Text>
        {review && adding.device ? (
          <>
            <Text style={s.text}>{`Add ${adding.name}?`}</Text>
            <Text style={s.text}>It will share this phone’s access to your devices.</Text>
            <Button title={adding.stage === 'adding' ? 'Adding…' : 'Add device'} primary
              disabled={disabled} onPress={() => { run(() => client.confirmAdd!(adding.device!)); }} />
            <Button title="Cancel invitation" onPress={close} disabled={adding?.stage === 'adding'} />
          </>
        ) : invite ? (
          <>
            <Text style={s.text}>{invite.joined ? 'Checking the new device…' : 'Open Togle on the other device and paste this invitation.'}</Text>
            {!invite.joined && (
              <Button title="Share invitation" disabled={disabled} primary onPress={() => {
                run(async () => {
                  if (invite.expiresAt <= Date.now()) {
                    client.cancelAdd!();
                    throw new Error('This invitation expired. Create a new one.');
                  }
                  await Share.share({ message: invite.code });
                });
              }} />
            )}
            <Button title="Cancel invitation" onPress={close} disabled={adding?.stage === 'adding'} />
          </>
        ) : (
          <>
            {adding?.stage === 'added' && <Text style={s.text} accessibilityLiveRegion="polite">{`${adding.name} was added.`}</Text>}
            {adding?.stage === 'joining' && <Text style={s.text}>Creating an invitation…</Text>}
            <Button title={adding?.stage === 'joining' ? 'Cancel invitation' : 'Done'} onPress={close} />
          </>
        )}
        <ErrorMessage message={error || adding?.message || ''} />
      </Sheet>
    </>
  );
}

/** How far a page comes in from, and a list steps aside to: a short way, with a fade, as Android moves between pages. */
const PAGE_SHIFT = 30;

/**
 * Keep each pane laid out so its scroll offset survives opening a session or switching tabs. One page gives way to the
 * next the way Android does it: what leaves fades out first, and only then does what comes show, so two pages are
 * never seen through each other. A page comes in from the side it was put away to, and leaves to it: a session to the
 * right, the list under it to the left, a tab on the spot. What is pressed counts at once; the movement only follows.
 */
function Pane({
  active,
  detail,
  full,
  narrow,
  shift = 0,
  onGone,
  children,
}: {
  active: boolean;
  detail?: boolean;
  full?: boolean;
  /** A single list reads best as a column; the device view takes the width for two columns of computers. */
  narrow?: boolean;
  /** Where it is while put away, to the right (more than 0) or to the left of its place. */
  shift?: number;
  /** Put away and off the screen: a page that was closed can be dropped now. */
  onGone?(): void;
  children: React.ReactNode;
}) {
  const still = useStill();
  // A page that is opened comes in; the lists are simply there when the app starts.
  const start = active && !(detail && !still) ? 1 : 0;
  // Its place, from put away (0) to where it belongs (1), and how much of it is seen.
  const [place] = useState(() => new Animated.Value(start));
  const [seen] = useState(() => new Animated.Value(start));
  const at = useRef(start);
  const away = useRef(shift);
  if (!active) away.current = shift;
  const gone = useRef(onGone);
  gone.current = onGone;
  const [moving, setMoving] = useState(false);
  useEffect(() => {
    const to = active ? 1 : 0;
    if (still) {
      at.current = to;
      place.setValue(to);
      seen.setValue(to);
      setMoving(false);
      if (!active) gone.current?.();
      return;
    }
    if (at.current === to) return;
    at.current = to;
    setMoving(true);
    const run = Animated.parallel(
      active
        ? [
            // It shows fast once the other page is gone, and glides the rest of its way while it is read.
            Animated.timing(seen, {
              toValue: 1,
              delay: motion.leave,
              duration: motion.page - motion.leave,
              easing: arriving,
              useNativeDriver: true,
            }),
            Animated.timing(place, {
              toValue: 1,
              delay: motion.leave,
              duration: motion.page - motion.leave,
              easing: passing,
              useNativeDriver: true,
            }),
          ]
        : [
            Animated.timing(seen, {
              toValue: 0,
              duration: motion.leave,
              easing: Easing.linear,
              useNativeDriver: true,
            }),
            Animated.timing(place, {
              toValue: 0,
              duration: motion.leave,
              easing: leaving,
              useNativeDriver: true,
            }),
          ],
    );
    run.start(({ finished }) => {
      if (!finished) return;
      setMoving(false);
      if (!active) gone.current?.();
    });
    return () => run.stop();
  }, [active, still, place, seen]);
  return (
    <Animated.View
      style={[
        StyleSheet.absoluteFill,
        {
          opacity: seen,
          transform: [
            {
              translateX: place.interpolate({
                inputRange: [0, 1],
                outputRange: [away.current, 0],
              }),
            },
          ],
        },
      ]}
      // A page that fades is drawn once and moved as a picture, on Android too.
      renderToHardwareTextureAndroid={moving}
      pointerEvents={active ? 'auto' : 'none'}
      accessibilityElementsHidden={!active}
      importantForAccessibility={active ? 'auto' : 'no-hide-descendants'}
    >
      {detail || full ? (
        children
      ) : (
        <ListPage narrow={narrow}>{children}</ListPage>
      )}
    </Animated.View>
  );
}

function ListPage({ narrow, tasks, children }: {
  narrow?: boolean;
  tasks?: boolean;
  children: React.ReactNode;
}) {
  const { s, colors } = useTheme();
  const gutter = useGutter();
  const keyboard = useKeyboardSpace();
  return (
    <View ref={keyboard.ref} onLayout={keyboard.onLayout} style={[s.fill, { paddingBottom: keyboard.space }]}>
      <ScrollView
        style={[s.fill, tasks && { backgroundColor: colors.surface }]}
        contentContainerStyle={[
          s.page,
          styles.page,
          tasks && { paddingTop: 6 },
          { paddingHorizontal: gutter },
          narrow ? { maxWidth: 660 + 2 * gutter } : styles.wide,
        ]}
        keyboardShouldPersistTaps="handled"
      >
        {children}
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  page: { alignSelf: 'center', width: '100%' },
  wide: { maxWidth: 1040 },
  addDevice: { minHeight: 44, borderRadius: 14, paddingHorizontal: 12, flexDirection: 'row', gap: 5, alignItems: 'center' },
  dim: { opacity: 0.5 },
  tabBar: { borderTopWidth: 1 },
  tabs: {
    flexDirection: 'row',
    alignSelf: 'center',
    width: '100%',
    maxWidth: 550,
  },
  tab: {
    flex: 1,
    minHeight: 64,
    gap: 1,
    alignItems: 'center',
    justifyContent: 'center',
  },
  geniBadge: {
    position: 'absolute', right: -5, top: -4, minWidth: 19, minHeight: 19,
    paddingHorizontal: 3, alignItems: 'center', justifyContent: 'center', borderRadius: 12, borderWidth: 1,
  },
  tabIcon: {
    width: 49,
    height: 28,
    alignItems: 'center',
    justifyContent: 'center',
  },
  tabHighlight: { borderRadius: 17 },
});
