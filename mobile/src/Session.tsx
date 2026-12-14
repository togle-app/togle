import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  type LayoutChangeEvent,
  useWindowDimensions,
  View,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
} from 'react-native';
import { canReopenChat, chatContinueToken, deviceUpdateInstructions } from '../../src/shared/reach';
import { sessionStatus } from '../../src/shared/session-status';
import { chatClock } from '../../src/shared/chat-display';
import { cleanQuote, replyWords } from '../../src/shared/quote';
import { approvalConfirmation, approvalTitle, canReviewApproval, type ApprovalChoice } from '../../src/shared/remote-approval';
import {
  ChatDock,
  ChatQueue,
  EMPTY_DRAFT,
  MESSAGE_LIMIT,
  QueuedReplies,
  ReplyNotice,
  type ChatDraft,
  type ChangeDraft,
} from './ChatDock';
import { activityKey, ChatThread, type Answer, type LoadPicture } from './ChatThread';
import type { Device, PhoneChatAction, PhoneChatResult, PhoneReply, QueuedRemoteReply, RemoteReplyConfirmation, Request, Task } from './device-client';
import { AgentMark, agentName, Icon } from './icons';
import { Appear, Spin, Turn, useStill } from './motion';
import type {
  PhoneActivity,
  PhoneSessionReport,
} from './phone-report';
import {
  AccountLimits,
  reportKey,
  UsageReadings,
  usePhoneReportState,
  type KeptReports,
  type LoadReport,
} from './ReportUsage';
import { matchingQueueCount, unplaced, type SentMessage } from './sent';
import {
  Button,
  ErrorMessage,
  Rounded,
  dimmed,
  useKeyboardSpace,
  useLate,
  useTheme,
} from './ui';

export type ChangeSent = (
  update: (sent: SentMessage[]) => SentMessage[],
) => void;

const wordsOf = (failure: unknown, otherwise: string) =>
  failure instanceof Error ? failure.message : otherwise;
const EMPTY_QUEUED: QueuedRemoteReply[] = [];

const sessionDate = new Intl.DateTimeFormat(undefined, {
  year: 'numeric',
  month: 'short',
  day: 'numeric',
  hour: 'numeric',
  minute: '2-digit',
});

/** An absolute local time stays accurate without a timer per row. Older hosts can omit it or send zero. */
export function SessionUpdated({ at }: { at?: number }) {
  const { s } = useTheme();
  if (typeof at !== 'number' || !Number.isSafeInteger(at) || at <= 0 || at >= 8.64e15) return null;
  return <Text style={s.meta}>{'Updated ' + sessionDate.format(at)}</Text>;
}

export function StatusPill({
  task,
  active = true,
  online = true,
  announce = false,
}: {
  task?: Task;
  active?: boolean;
  online?: boolean;
  announce?: boolean;
}) {
  const { colors, s } = useTheme();
  if (!task && online) return null;
  const { state, label } = sessionStatus(task, online);
  const palette = {
    waiting: [colors.wait, colors.amber],
    working: [colors.accent, colors.tint],
    watching: [colors.accent, colors.tint],
    idle: [colors.good, colors.green],
    stopped: [colors.muted, colors.raised],
    failed: [colors.danger, colors.dangerSoft],
  };
  const [ink, fill] = palette[state];
  // The open ring spins during an active turn. Other states use still marks.
  const mark =
    state === 'working'
      ? [
          styles.ring,
          styles.openRing,
          {
            borderTopColor: ink,
            borderBottomColor: ink,
            borderLeftColor: ink,
          },
        ]
      : state === 'idle' || state === 'watching'
      ? [styles.ring, { borderColor: ink }]
      : [{ backgroundColor: ink }, state === 'stopped' && styles.square];
  return (
    <View style={[styles.pill, { backgroundColor: fill }]}>
      {state === 'working' ? (
        <Spin on={active} style={[styles.dot, mark]} />
      ) : (
        <View style={[styles.dot, mark]} />
      )}
      <Text style={[s.tiny, styles.pillLabel, { color: ink }]} accessibilityLiveRegion={announce ? 'polite' : undefined}>{label}</Text>
    </View>
  );
}

/** Keep the timer's renders local. Ticking must never refresh the report or scroll the conversation. */
function TurnProgress({ since }: { since?: number }) {
  const { colors, s } = useTheme();
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!since) return;
    setNow(Date.now());
    const interval = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(interval);
  }, [since]);
  return (
    <View testID="turn-progress" style={styles.progress}>
      <Spin on style={[styles.ring, styles.openRing, { borderColor: colors.accent }]} />
      <Text style={s.meta}>Working…</Text>
      {since !== undefined && since > 946684800000 && now >= since && (
        <Text style={[s.meta, styles.duration]}>{chatClock(now - since)}</Text>
      )}
    </View>
  );
}

function SessionNavigation({
  host,
  role,
  folder,
  title,
  detailsOpen,
  side,
  onBack,
  onToggleDetails,
}: {
  host: string;
  role: Device['role'];
  folder?: string;
  title: string;
  detailsOpen: boolean;
  side: number;
  onBack(): void;
  onToggleDetails?(): void;
}) {
  const { s, colors } = useTheme();
  return (
    <View style={[styles.breadcrumb, { paddingHorizontal: side }]}>
      <Rounded radius={8} style={styles.backFrame}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Back to Agents"
          onPress={onBack}
          android_ripple={{ color: colors.line }}
          style={styles.back}
        >
          <Icon name="left" color={colors.accent} size={19} />
          <Text style={[s.label, { color: colors.accent }]}>Agents</Text>
        </Pressable>
      </Rounded>
      {onToggleDetails ? (
        <>
          <Text accessibilityRole="header" numberOfLines={1} style={[s.strong, s.grow]}>{title}</Text>
          <Rounded radius={8}>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Session details"
              accessibilityState={{ expanded: detailsOpen }}
              onPress={onToggleDetails}
              android_ripple={{ color: colors.line }}
              style={styles.back}
            >
              <Text style={[s.label, { color: colors.accent }]}>Details</Text>
              <Turn open={detailsOpen}>
                <Icon name="right" color={colors.accent} size={14} />
              </Turn>
            </Pressable>
          </Rounded>
        </>
      ) : (
        <View style={[styles.location, s.grow]}>
          <View style={[styles.hostChip, { backgroundColor: colors.tint }]}>
            <Icon name={role === 'server' ? 'server' : 'laptop'} size={14} color={colors.accent} />
            <Text numberOfLines={1} style={[s.small, styles.model, { color: colors.accent }]}>{host}</Text>
          </View>
          {!!folder && <Text numberOfLines={1} style={[s.meta, styles.folder]}>{folder}</Text>}
        </View>
      )}
    </View>
  );
}

function SessionHeader({
  active,
  host,
  task,
  title,
  compact,
  showStatus,
  agent,
  details,
  updatedAt,
  side,
  onLayout,
}: {
  active: boolean;
  host: Device;
  task?: Task;
  title: string;
  compact: boolean;
  showStatus: boolean;
  agent: string;
  details?: PhoneSessionReport;
  updatedAt?: number;
  side: number;
  onLayout(event: LayoutChangeEvent): void;
}) {
  const { s, colors } = useTheme();
  const { fontScale } = useWindowDimensions();
  const model = details?.model;
  const limits = host.agentUsage === false ? undefined : details?.usage.limits;
  // Both captions take the room of the longer one, so the readings line up.
  const caption = { width: Math.round(104 * Math.min(fontScale, 1.6)) };
  return (
    <View
      onLayout={onLayout}
      style={compact ? undefined : [styles.headerBand, { backgroundColor: colors.surface }]}
    >
      <View style={[styles.header, { paddingHorizontal: side }]}>
        {!compact && (
          <Text accessibilityRole="header" numberOfLines={2} style={[s.h1, styles.title]}>{title}</Text>
        )}
        <View testID="session-identity" style={styles.identity}>
          {showStatus && <StatusPill task={task} online={host.online} active={active} announce />}
          <View style={styles.agent}>
            <AgentMark agent={agent} size={19} bare />
            <Text style={[s.small, { color: colors.ink }]}>{agent}</Text>
          </View>
          {!!model && <Text style={[s.meta, styles.model]}>{model}</Text>}
        </View>
        <SessionUpdated at={updatedAt} />
        {!host.online && (
          <Text style={[s.meta, styles.offline]}>
            {host.updateRequired ? deviceUpdateInstructions(host.role) : host.name + ' is offline.'}
          </Text>
        )}
        {details && (
          <View style={styles.usage}>
            <View style={styles.usageRow}>
              <View style={[styles.usageLabel, caption]}>
                <Icon name="usage" color={colors.muted} size={14} />
                <Text style={[s.small, styles.wrapping]}>This session</Text>
              </View>
              <View style={s.grow}>
                <UsageReadings readings={details.usage.readings} />
              </View>
            </View>
            {!!limits?.length && (
              <View style={styles.usageRow}>
                <View style={[styles.usageLabel, caption]}>
                  <Icon name="clock" color={colors.muted} size={14} />
                  <Text style={[s.small, styles.wrapping]}>Account limits</Text>
                </View>
                <View style={s.grow}>
                  <AccountLimits limits={limits} />
                </View>
              </View>
            )}
          </View>
        )}
      </View>
    </View>
  );
}

const EMPTY_ACTIVITY: PhoneActivity[] = [];

function replyPermissionHelp(host: Device): string {
  const action = host.phoneAccessViaManager === 'control'
    ? 'turn Allow control off and back on to include Chat'
    : 'turn on Allow control';
  if (host.phoneAccessViaManager && host.phoneAccessViaManager !== 'chat' &&
      host.phoneManager?.device !== host.device && (host.phoneManager || host.role === 'server')) {
    const name = host.phoneManager?.name ?? 'the managing computer';
    return `On ${name}, open Settings → Devices. Under this phone, select ${host.name} and ${action}.`;
  }
  if (host.role === 'server') {
    return `Check remote control on ${host.name} with togle-beta setup. Then check this phone in Settings → Devices on the managing computer.`;
  }
  return `On ${host.name}, open Togle → Settings → Devices and ${action} for this phone.`;
}

function messageId() {
  const random = (
    globalThis as typeof globalThis & {
      crypto: { getRandomValues(bytes: Uint8Array): Uint8Array };
    }
  ).crypto;
  return Array.from(random.getRandomValues(new Uint8Array(12)), byte =>
    byte.toString(16).padStart(2, '0'),
  ).join('');
}

export function Session({
  host,
  task,
  sessionKey,
  title,
  agent,
  request,
  answers,
  canReply,
  active,
  loadReport,
  loadPicture,
  onBack,
  onReply,
  draft = EMPTY_DRAFT,
  changeDraft,
  sent,
  changeSent,
  kept,
  onChat,
  queuedReplies = EMPTY_QUEUED,
  confirmation,
  onQueueReply,
  onCancelReply,
}: {
  host: Device;
  task: Task | undefined;
  /** The session's key, known also while its computer is offline and lists no session. */
  sessionKey?: string;
  title: string;
  agent: string;
  request: Request | undefined;
  answers: Answer[];
  canReply: boolean;
  active: boolean;
  loadReport: LoadReport;
  loadPicture?: LoadPicture;
  onBack(): void;
  onReply(choice: number, after?: string): void;
  draft?: ChatDraft;
  changeDraft?: ChangeDraft;
  /** Messages written here that the computer's record does not show yet. Kept by the caller, so they outlive this page. */
  sent?: SentMessage[];
  changeSent?: ChangeSent;
  /** Conversations read before: this one opens with what was read last and is read again behind it. */
  kept?: KeptReports;
  onChat?(action: PhoneChatAction): Promise<PhoneChatResult>;
  queuedReplies?: QueuedRemoteReply[];
  confirmation?: RemoteReplyConfirmation;
  onQueueReply?(message: PhoneReply): Promise<void>;
  onCancelReply?(reply: QueuedRemoteReply): Promise<void>;
}) {
  const { s, colors } = useTheme();
  const keyboard = useKeyboardSpace();
  const still = useStill();
  const { width, height, fontScale } = useWindowDimensions();
  const [headerHeight, setHeaderHeight] = useState(0);
  const [detailsOpen, setDetailsOpen] = useState(false);
  const compactHeader = width > height || height < 620;
  // Large type and the keyboard can leave too little space for a pinned heading.
  const fixedHeader =
    !compactHeader &&
    fontScale <= 1.35 &&
    keyboard.space === 0 &&
    headerHeight <= height / 3;
  // The conversation keeps 14 beside it on a phone and up to 26 on a tablet, where it is a column with an edge each side.
  const side = Math.round(Math.min(26, Math.max(14, width * 0.03)));
  const scroll = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const key = task?.key ?? sessionKey;
  const place = reportKey(host.device, key);
  const previousUpdate = useRef<{ place: string; at?: number }>(undefined);
  const currentSnapshot = host.online && !host.tasksPending;
  const updatedAt = currentSnapshot
    ? task?.updatedAt
    : task?.updatedAt ?? (previousUpdate.current?.place === place ? previousUpdate.current.at : undefined);
  useEffect(() => {
    if (currentSnapshot) previousUpdate.current = { place, at: task?.updatedAt };
  }, [currentSnapshot, place, task?.updatedAt]);
  const measured = useRef({ content: 0, viewport: 0 });
  const previousScroll = useRef<{
    content: number;
    viewport: number;
    y: number;
  }>(undefined);
  const dragging = useRef(false);
  const followsLatest = useRef(true);
  const [away, setAway] = useState(false);
  useEffect(() => {
    if (!active) return;
    dragging.current = false;
    previousScroll.current = undefined;
    followsLatest.current = true;
    setAway(false);
    if (measured.current.content && measured.current.viewport)
      scroll.current?.scrollToEnd({ animated: false });
  }, [active, place]);
  // What a session shows when it opens is simply there. A question or a hand-back that comes later settles in.
  const opened = useRef(false);
  useEffect(() => {
    opened.current = true;
  }, []);
  const [actionError, setActionError] = useState('');
  const [activityRevision, setActivityRevision] = useState(0);
  // What goes to the computer goes one after the other, in the order of the presses: no press is lost to another.
  const outbox = useRef<Promise<unknown>>(Promise.resolve());
  const [stopping, setStopping] = useState(false);
  const [opening, setOpening] = useState<string>();
  const openingToken = useRef<string | undefined>(undefined);
  const stopPending = useRef<symbol | undefined>(undefined);
  const approvalInFlight = useRef(false);
  const [decision, setDecision] = useState<{ token: string; choice: ApprovalChoice;
    state: 'sending' | 'confirmed' | 'failed'; error?: string }>();
  const lastSentDraft = useRef<ChatDraft | undefined>(undefined);
  const sendingIds = useRef(new Set<string>()).current;
  const stopHeld = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [queueBusy, setQueueBusy] = useState<'send' | 'remove'>();
  const queuePending = useRef(false);
  const [gone, setGone] = useState<{ revision: string; places: number[] }>();
  const [ownSent, setOwnSent] = useState<SentMessage[]>([]);
  const sentHere = sent ?? ownSent;
  const changeSentHere: ChangeSent = changeSent ?? setOwnSent;
  const canSend =
    !!onChat && !!changeDraft && canReply && task?.canSend === true;
  const continueToken = currentSnapshot && canReply && onChat && task?.canRead && canReopenChat(task)
    ? chatContinueToken(task.handoff) : undefined;
  const needsReplyPermission = !canReply || host.phoneAccessViaManager === 'view' || host.phoneAccessViaManager === 'control';
  const queueBeforeSend = !host.updateRequired && !!onQueueReply && (!canSend || queuedReplies.some(reply => reply.state !== 'failed'));
  const canCompose = canSend || queueBeforeSend;
  const currentAnswer = answers.find(answer => answer.request === request?.id);
  const pending =
    currentSnapshot &&
    request &&
    (!currentAnswer || currentAnswer.phase === 'failed')
      ? request
      : undefined;
  const reviewable = currentSnapshot && canReply && onChat && task?.mine && task.state === 'waiting'
    ? task.pending : undefined;
  const review = useMemo(() => reviewable?.find(canReviewApproval), [reviewable]);
  const currentDecision = review?.approval === decision?.token ? decision : undefined;
  const approval = currentDecision?.state === 'confirmed' ? undefined : review;
  const decidingApproval = decision?.state === 'sending';
  const pendingDecision = currentDecision?.state === 'sending' ? currentDecision.choice : undefined;
  // The agent waits for something this phone was not given: the answer is made on its computer.
  const handBack =
    currentSnapshot && task?.state === 'waiting' && !pending && !currentAnswer && !review;
  const stopInCard = handBack && canSend && task?.canStop === true;
  const displayName = agentName(task?.agent ?? agent);
  const deviceIcon = host.role === 'server' ? 'server' : 'laptop';
  const { report, status, clockProblem, retry, loadEarlier, readingEarlier, earlierProblem } = usePhoneReportState(
    host,
    active && !!task,
    loadReport,
    key,
    task?.updatedAt?.toString(),
    kept,
    task && JSON.stringify([task.state, activityRevision, task.pending.map(item => item.id)]),
    confirmation?.id,
  );
  // What was read stays while the computer is offline. A session an online computer no longer lists is not shown.
  const details =
    (task || !host.online) && report?.kind === 'session' && report.task === key
      ? report
      : undefined;
  const loading = !!task && status === 'loading';
  // A read that takes a moment shows no sign: the sign comes when it lasts.
  const late = useLate(loading);
  const unread = !!task && (status === 'failed' || !!clockProblem);
  const activity = details?.activity ?? EMPTY_ACTIVITY;
  const queue = details?.queue;
  const queueRevision = queue?.revision;
  useEffect(() => {
    setGone(previous => previous?.revision === queueRevision ? previous : undefined);
  }, [queueRevision]);
  const waitingSent = useMemo(
    () => unplaced(sentHere, activity, queue),
    [sentHere, activity, queue],
  );
  const queuedIds = queuedReplies.length ? new Set(queuedReplies.map(reply => reply.id)) : undefined;
  const visibleSent = queuedIds ? waitingSent.filter(message => !queuedIds.has(message.id)) : waitingSent;
  // A message the record shows now has no card of its own any more, for good.
  useEffect(() => {
    if (waitingSent !== sentHere)
      changeSentHere(list => unplaced(list, activity, queue));
  }, [waitingSent, sentHere, changeSentHere, activity, queue]);
  const lastEntry = activity.at(-1);
  const turnPrompt = useMemo(() => {
    for (let i = activity.length - 1; i >= 0; i--) {
      if (activity[i].kind === 'you' && !activity[i].queued) return activity[i];
    }
  }, [activity]);
  const promptKey = turnPrompt && place + ':' + activityKey(turnPrompt);
  const completed = useRef<string | undefined>(undefined);
  const working = sessionStatus(task, currentSnapshot).state === 'working';
  useEffect(() => {
    if (currentSnapshot && !working && task?.state !== 'waiting') completed.current = promptKey;
  }, [currentSnapshot, working, task?.state, promptKey]);
  const sessionTitle = task?.title ?? title;
  const header = (
    <SessionHeader
      active={active}
      host={host}
      task={task}
      title={sessionTitle}
      compact={compactHeader}
      showStatus={fixedHeader}
      agent={displayName}
      details={details}
      updatedAt={updatedAt}
      side={side}
      onLayout={event => setHeaderHeight(event.nativeEvent.layout.height)}
    />
  );
  const error =
    currentAnswer?.error ?? (!pending ? answers.at(-1)?.error : undefined);
  const displayedAnswer = answers.some(answer => answer.phase !== 'failed');
  const card = [
    styles.question,
    {
      borderColor: colors.line,
      borderLeftColor: colors.wait,
      backgroundColor: colors.surface,
    },
  ];

  function trackPosition({
    nativeEvent,
  }: NativeSyntheticEvent<NativeScrollEvent>) {
    const { contentSize, layoutMeasurement, contentOffset } = nativeEvent;
    if (!active || !layoutMeasurement.height) return;
    const content = contentSize.height;
    const viewport = layoutMeasurement.height;
    const y = Math.max(0, Math.min(contentOffset.y, content - viewport));
    const previous = previousScroll.current;
    previousScroll.current = { content, viewport, y };
    const following = content - viewport - y < 64;
    // Resizing the keyboard or receiving a message can put the old offset far from the new end.
    // Only a drag or movement through unchanged content changes the reader's decision to follow.
    if (
      !dragging.current &&
      (!previous ||
        previous.content !== content ||
        previous.viewport !== viewport ||
        (followsLatest.current
          ? y >= previous.y
          : y <= previous.y && following))
    )
      return;
    if (following === followsLatest.current) return;
    followsLatest.current = following;
    setAway(!following);
  }

  function positionThread() {
    const { content, viewport } = measured.current;
    if (active && content && viewport && followsLatest.current && !dragging.current) {
      scroll.current?.scrollToEnd({ animated: false });
    }
  }

  // The pressed look of Stop gives way to the computer's own word as soon as the task changes.
  const state = task?.state;
  useEffect(() => {
    clearTimeout(stopHeld.current);
    stopPending.current = undefined;
    setStopping(false);
  }, [state]);
  useEffect(() => () => {
    stopPending.current = undefined;
    clearTimeout(stopHeld.current);
  }, []);

  function latest() {
    dragging.current = false;
    previousScroll.current = undefined;
    followsLatest.current = true;
    setAway(false);
    scroll.current?.scrollToEnd({ animated: !still });
  }

  function showEarlier() {
    if (!loadEarlier || readingEarlier) return;
    followsLatest.current = false;
    setAway(true);
    loadEarlier();
  }

  /** Hands an action to the computer after the ones pressed before it, and reads the conversation again after. */
  function act(action: PhoneChatAction) {
    const send = onChat;
    const run = () => {
      if (!send) throw new Error('Continue this conversation on its computer.');
      return send(action);
    };
    const result = outbox.current.then(run, run);
    outbox.current = result.then(
      () => undefined,
      () => undefined,
    );
    return result.finally(() => setActivityRevision(value => value + 1));
  }

  function decideApproval(what: ApprovalChoice) {
    const token = approval?.approval;
    if (!approval || !token || approvalInFlight.current) return;
    approvalInFlight.current = true;
    setDecision({ token, choice: what, state: 'sending' });
    setActionError('');
    act({ what, token, request: approval.id }).then(
      () => setDecision({ token, choice: what, state: 'confirmed' }),
      failure => setDecision({ token, choice: what, state: 'failed',
        error: wordsOf(failure, 'The host did not confirm the decision.') }),
    ).finally(() => {
      approvalInFlight.current = false;
    });
  }

  function deliver(message: SentMessage) {
    if (sendingIds.has(message.id)) return;
    sendingIds.add(message.id);
    const settle = (change: Partial<SentMessage>) =>
      changeSentHere(list =>
        list.map(item =>
          item.id === message.id ? { ...item, ...change } : item,
        ),
      );
    act({ what: 'send-message', id: message.id, createdAt: message.at, text: message.text,
      ...(message.quote ? { quote: message.quote } : {}) }).then(
      delivery => {
        if (delivery === 'waiting') return forget(message);
        settle({
          phase: delivery === 'queued' ? 'queued' : 'sent',
          error: undefined,
        });
      },
      failure =>
        settle({
          phase: 'failed',
          error: wordsOf(failure, 'The computer did not confirm the message.'),
        }),
    ).finally(() => sendingIds.delete(message.id));
  }

  function sendDraft() {
    const text = draft.text.trim();
    if (!canCompose || !changeDraft || !text || text.length > MESSAGE_LIMIT || lastSentDraft.current === draft)
      return;
    lastSentDraft.current = draft;
    const id = messageId();
    const body = { text, ...(draft.quote ? { quote: draft.quote } : {}) };
    setActionError('');
    if (queueBeforeSend && onQueueReply) {
      onQueueReply({ what: 'send-message', id, ...body }).then(() => {
        changeDraft(current => current === draft ? EMPTY_DRAFT : current);
        latest();
      }, failure => {
        if (lastSentDraft.current === draft) lastSentDraft.current = undefined;
        setActionError(wordsOf(failure, 'Could not queue this reply.'));
      });
      return;
    }
    const message: SentMessage = {
      id,
      ...body,
      at: Date.now(),
      known: activity.filter(entry => entry.kind === 'you').map(activityKey),
      knownQueued: matchingQueueCount(replyWords(body), queue),
      phase: 'sending',
    };
    // In the conversation and out of the box at the press. The computer's answer turns its clock into a tick.
    changeSentHere(list => [...list, message]);
    changeDraft(() => EMPTY_DRAFT);
    latest();
    deliver(message);
  }

  /** Preserve the id and original send time when asking the host for a missing receipt. */
  function sendAgain(message: SentMessage) {
    if (!canSend || message.phase !== 'failed' || sendingIds.has(message.id)) return;
    changeSentHere(list =>
      list.map(item =>
        item.id === message.id
          ? { ...item, phase: 'sending', error: undefined }
          : item,
      ),
    );
    deliver(message);
  }

  function forget(message: SentMessage) {
    changeSentHere(list => list.filter(item => item.id !== message.id));
  }

  function stopTask() {
    if (!canSend || !task?.canStop || stopPending.current) return;
    const command = Symbol();
    stopPending.current = command;
    setStopping(true);
    setActionError('');
    act({ what: 'stop' }).then(
      // Pressed until the task changes, or a moment after the computer answered and nothing changed.
      () => {
        if (stopPending.current === command)
          stopHeld.current = setTimeout(() => {
            stopPending.current = undefined;
            setStopping(false);
          }, 1500);
      },
      failure => {
        if (stopPending.current !== command) return;
        stopPending.current = undefined;
        setStopping(false);
        setActionError(
          wordsOf(failure, 'The computer did not confirm the action.'),
        );
      },
    );
  }

  function continueSession() {
    if (!continueToken || openingToken.current === continueToken) return;
    const token = continueToken;
    openingToken.current = token;
    setOpening(token);
    setActionError('');
    act({ what: 'take-over', token }).catch(failure => {
      if (openingToken.current === token) setActionError(wordsOf(failure, 'The host could not continue this session.'));
    }).finally(() => {
      if (openingToken.current === token) {
        openingToken.current = undefined;
        setOpening(undefined);
      }
    });
  }

  function changeQueue(action: 'send' | 'remove', index?: number) {
    if (!canSend || !queue || queuePending.current) return;
    queuePending.current = true;
    const revision = queue.revision;
    setQueueBusy(action);
    setActionError('');
    // A removed message leaves the screen at the press. It is back if the computer did not take it out.
    if (action === 'remove' && index !== undefined)
      setGone({ revision, places: [index] });
    act({
      what: 'manage-queue',
      revision,
      action,
      ...(index === undefined ? {} : { index }),
    })
      .then(
        () => undefined,
        failure => {
          setGone(undefined);
          setActionError(
            wordsOf(failure, 'The computer did not confirm the action.'),
          );
        },
      )
      .finally(() => {
        queuePending.current = false;
        setQueueBusy(undefined);
      });
  }

  function reviseDraft(text: string) {
    setActionError('');
    changeDraft?.(current => ({ ...current, text }));
  }

  const quoteReply = useCallback((words: string) => {
    const quote = cleanQuote(words);
    changeDraft?.(current => quote ? { ...current, quote } : { text: current.text });
  }, [changeDraft]);

  return (
    <View
      ref={keyboard.ref}
      onLayout={keyboard.onLayout}
      style={[s.fill, { paddingBottom: keyboard.space }]}
    >
      <View
        style={[
          styles.screen,
          { backgroundColor: colors.surface, borderColor: colors.line },
          width > 800 && styles.column,
        ]}
      >
        <View
          testID="session-navigation-band"
          style={!fixedHeader ? [styles.headerBand, { backgroundColor: colors.surface }] : undefined}
        >
          <SessionNavigation
            host={host.name}
            role={host.role}
            folder={task?.folder}
            title={sessionTitle}
            detailsOpen={detailsOpen}
            side={side}
            onBack={onBack}
            onToggleDetails={compactHeader ? () => setDetailsOpen(open => !open) : undefined}
          />
          {!fixedHeader && (task || !host.online) && (
            <View style={[styles.statusLine, { paddingHorizontal: side }]}>
              <StatusPill task={task} online={host.online} active={active} announce />
              {compactHeader && (
                <View style={styles.hostIdentity}>
                  <Icon name={host.role === 'server' ? 'server' : 'laptop'} color={colors.muted} size={15} />
                  <Text numberOfLines={1} style={[s.small, styles.model]}>{host.name}</Text>
                  {detailsOpen && !!task?.folder && <Text numberOfLines={1} style={[s.meta, styles.model]}> / {task.folder}</Text>}
                </View>
              )}
            </View>
          )}
          {compactHeader && detailsOpen && (
            <ScrollView style={[styles.detailsPanel, { maxHeight: Math.max(44, (height - keyboard.space) * 0.28) }]}
              keyboardShouldPersistTaps="handled">
              {header}
            </ScrollView>
          )}
        </View>
        {fixedHeader && header}
        <View style={s.grow}>
          <ScrollView
            ref={scroll}
            style={s.grow}
            onScroll={trackPosition}
            onScrollBeginDrag={() => {
              dragging.current = true;
            }}
            onScrollEndDrag={event => {
              trackPosition(event);
              dragging.current = false;
            }}
            scrollEventThrottle={32}
            keyboardShouldPersistTaps="handled"
            nestedScrollEnabled
            onLayout={event => {
              measured.current.viewport = event.nativeEvent.layout.height;
              positionThread();
            }}
            onContentSizeChange={(_width, contentHeight) => {
              measured.current.content = contentHeight;
              positionThread();
            }}
          >
            {!compactHeader && !fixedHeader && header}
            <View
              style={[styles.thread, { paddingHorizontal: side }]}
              testID="session-conversation"
            >
              {details?.history?.earlier ? (
                <>
                  <Button title={readingEarlier ? 'Reading earlier messages…' : 'Show earlier'}
                    link disabled={!loadEarlier || readingEarlier} testID="chat-show-earlier" onPress={showEarlier} />
                  {earlierProblem ? (
                    <Text style={s.secondary} accessibilityLiveRegion="polite">{earlierProblem}</Text>
                  ) : null}
                </>
              ) : null}
              {!activity.length && !!task?.line && (
                <Text selectable style={s.message}>
                  {task.line}
                </Text>
              )}
              <ChatThread
                activity={activity}
                answers={answers}
                agent={displayName}
                sent={visibleSent}
                loadPicture={loadPicture}
                onQuote={canCompose && changeDraft && !host.updateRequired ? quoteReply : undefined}
                onRetry={canSend ? sendAgain : undefined}
                onRemove={forget}
              />
              {active && working && !pending && !approval && !unread && !loading && (
                <TurnProgress since={completed.current === promptKey ? undefined : turnPrompt?.at} />
              )}
              {onCancelReply && queuedReplies.length ? (
                <QueuedReplies replies={queuedReplies} deviceName={() => host.name} onRemove={onCancelReply} />
              ) : null}
              {confirmation && (
                <Text accessibilityLiveRegion="polite" style={s.secondary}>
                  {confirmation.delivery === 'queued' ? `Reply queued on ${host.name}.` : `Queued reply sent to ${host.name}.`}
                </Text>
              )}
              {pending ? (
                <Appear on={opened.current} testID="chat-question" style={card}>
                  <Text style={s.small}>{`On ${host.name}`}</Text>
                  <Text
                    accessibilityRole="header"
                    selectable
                    style={[s.h2, styles.questionTitle]}
                  >
                    {pending.question}
                  </Text>
                  {canReply ? (
                    <View style={styles.choices}>
                      {pending.choices?.map((choice, index) => (
                        <Rounded key={index}>
                          <Pressable
                            accessibilityRole="button"
                            testID={'answer-choice-' + index}
                            onPress={() =>
                              onReply(
                                index,
                                lastEntry ? activityKey(lastEntry) : undefined,
                              )
                            }
                            android_ripple={{ color: colors.line }}
                            style={({ pressed }) => [
                              s.button,
                              styles.choice,
                              dimmed(pressed),
                            ]}
                          >
                            <Text style={[s.buttonText, styles.choiceText]}>
                              {choice}
                            </Text>
                            <Icon name="right" color={colors.ink} size={19} />
                          </Pressable>
                        </Rounded>
                      ))}
                    </View>
                  ) : (
                    <Text style={s.secondary}>
                      {'Continue on ' + host.name}
                    </Text>
                  )}
                  <ErrorMessage message={error ?? ''} />
                </Appear>
              ) : (
                <>
                  {currentSnapshot && !task && !displayedAnswer && (
                    <Text
                      style={[
                        s.secondary,
                        styles.note,
                        { backgroundColor: colors.raised },
                      ]}
                    >
                      This session is no longer shared.
                    </Text>
                  )}
                  {!host.online &&
                    !activity.length &&
                    !waitingSent.length &&
                    !displayedAnswer && (
                      <Text
                        style={[
                          s.secondary,
                          styles.note,
                          { backgroundColor: colors.raised },
                        ]}
                      >
                        No conversation was saved on this phone before the
                        device went offline.
                      </Text>
                    )}
                  {late && (
                    <ActivityIndicator
                      color={colors.accent}
                      accessibilityLabel="Loading the conversation"
                      style={styles.loading}
                    />
                  )}
                  {unread && (
                    <View
                      style={[
                        styles.note,
                        styles.unread,
                        { backgroundColor: colors.raised },
                      ]}
                    >
                      <Text style={[s.secondary, s.grow]} accessibilityLiveRegion="polite">
                        {clockProblem ?? 'Could not load the conversation.'}
                      </Text>
                      <Button title="Try again" link onPress={retry} />
                    </View>
                  )}
                  {currentDecision?.state === 'confirmed' && (
                    <Text style={s.secondary} accessibilityLiveRegion="polite">
                      {approvalConfirmation(currentDecision.choice, host.name)}
                    </Text>
                  )}
                  {approval && (
                    <Appear on={opened.current} testID="chat-approval" style={card}>
                      <View style={styles.approvalHost}>
                        <Icon name={deviceIcon} size={15} color={colors.muted} />
                        <Text style={[s.small, styles.model]}>{`On ${host.name}`}</Text>
                      </View>
                      <Text accessibilityRole="header" style={[s.h2, styles.questionTitle]}>
                        {approvalTitle(approval)}
                      </Text>
                      {approval.folder && <Text selectable style={s.secondary}>{approval.folder}</Text>}
                      <Text selectable style={[s.message, s.mono, styles.reviewText, { backgroundColor: colors.raised }]}>
                        {approval.command ?? approval.files?.join('\n')}
                      </Text>
                      {approval.danger && <Text style={[s.secondary, { color: colors.danger }]}>{approval.danger}</Text>}
                      <View style={styles.approvalActions}>
                        <Button title={pendingDecision === 'allow-once' ? 'Allowing…' : 'Allow once'} primary
                          disabled={decidingApproval} onPress={() => decideApproval('allow-once')} />
                        <Button title={pendingDecision === 'refuse-approval' ? 'Refusing…' : 'Refuse'} danger
                          disabled={decidingApproval} onPress={() => decideApproval('refuse-approval')} />
                      </View>
                      <ErrorMessage message={currentDecision?.error ?? ''} />
                    </Appear>
                  )}
                  {handBack && (
                    <Appear
                      on={opened.current}
                      testID="session-hand-back"
                      style={card}
                    >
                      <Text
                        accessibilityRole="header"
                        style={[s.h2, styles.questionTitle]}
                      >
                        {'Continue on ' + host.name}
                      </Text>
                      <Text style={s.secondary}>
                        {displayName + ' is waiting for an answer there.'}
                      </Text>
                      {stopInCard && (
                        <Button
                          title={stopping ? 'Stopping…' : 'Stop task'}
                          danger
                          disabled={stopping}
                          style={styles.stopTask}
                          onPress={stopTask}
                        />
                      )}
                    </Appear>
                  )}
                  {task?.setup && (
                    <View testID="session-agent-setup" style={card} accessibilityRole="alert">
                      <Text style={[s.h2, styles.questionTitle]}>Agent setup needed</Text>
                      <Text style={s.secondary}>
                        {task.setup === 'model-provider'
                          ? `Run hermes model on ${host.name} to connect a model provider, then send your request again.`
                          : `Hermes could not build its terminal on ${host.name}. Install Hermes with a prebuilt terminal, then start a new task.`}
                      </Text>
                    </View>
                  )}
                  {currentSnapshot &&
                    task &&
                    task.state !== 'waiting' &&
                    !task.setup &&
                    !loading &&
                    !unread &&
                    !activity.length &&
                    !waitingSent.length &&
                    !queue?.messages.length &&
                    !task.line &&
                    !displayedAnswer && (
                      <Text
                        style={[
                          s.secondary,
                          styles.note,
                          { backgroundColor: colors.raised },
                        ]}
                      >
                        {host.phoneReports
                          ? 'This agent hasn’t shared messages from this session.'
                          : `Only the session overview is shared from ${host.name}.`}
                      </Text>
                    )}
                  <ErrorMessage message={error ?? ''} />
                </>
              )}
              {!!queue?.messages.length && (
                <ChatQueue
                  queue={queue}
                  host={host.name}
                  busy={queueBusy}
                  gone={
                    gone?.revision === queue.revision ? gone.places : undefined
                  }
                  onSend={canSend ? () => changeQueue('send') : undefined}
                  onRemove={
                    canSend ? index => changeQueue('remove', index) : undefined
                  }
                />
              )}
            </View>
          </ScrollView>
          {away && (
            <Appear style={styles.latestPlace}>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Go to the latest"
                onPress={latest}
                android_ripple={{ color: colors.line }}
                style={[
                  styles.latest,
                  { backgroundColor: colors.surface, borderColor: colors.line },
                ]}
              >
                <Icon name="down" color={colors.accent} size={14} />
                <Text style={[s.label, { color: colors.accent }]}>Latest</Text>
              </Pressable>
            </Appear>
          )}
        </View>
        {host.updateRequired ? null : canCompose ? (
          <ChatDock
            agent={displayName}
            draft={draft}
            waiting={queueBeforeSend || task?.state === 'waiting'}
            stopping={stopping}
            status={stopping ? 'Stopping…' : ''}
            error={actionError}
            side={side}
            onSend={sendDraft}
            onChange={reviseDraft}
            onRemoveQuote={() => quoteReply('')}
            stop={canSend && task?.canStop && !stopInCard ? stopTask : undefined}
          />
        ) : !currentSnapshot ? (
          <ReplyNotice
            icon={deviceIcon}
            title="Sending unavailable"
            detail={host.online ? `Waiting for ${host.name} to share this session.` : `${host.name} is offline.`}
            side={side}
          />
        ) : !task ? null : continueToken ? (
          <ReplyNotice icon={deviceIcon} title="Saved conversation" detail={`Continue this session on ${host.name} to reply here.`} side={side}>
            {!!actionError && <ErrorMessage message={actionError} />}
            <Button title={opening === continueToken ? 'Opening…' : 'Continue session'} disabled={opening === continueToken}
              style={styles.continueButton} onPress={continueSession} />
          </ReplyNotice>
        ) : !task.mine && task.canRead ? (
          <ReplyNotice
            icon="lock"
            title="Read-only conversation"
            detail={task.state === 'working' || task.state === 'waiting'
              ? `This session is still open on ${host.name}. Reply there.`
              : `Togle is showing the saved history. Continue this session on ${host.name}.`}
            side={side}
          />
        ) : needsReplyPermission ? (
          <ReplyNotice
            icon="lock"
            title="Phone replies are off"
            detail={replyPermissionHelp(host)}
            side={side}
          />
        ) : handBack ? null : (
          <ReplyNotice
            icon={deviceIcon}
            title={`Reply on ${host.name}`}
            side={side}
          />
        )}
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  continueButton: { alignSelf: 'flex-start', marginTop: 8 },
  screen: { flex: 1, width: '100%', maxWidth: 820, alignSelf: 'center' },
  column: { borderLeftWidth: 1, borderRightWidth: 1 },
  headerBand: {
    zIndex: 1,
    elevation: 4,
    shadowColor: '#000',
    shadowOpacity: 0.14,
    shadowRadius: 5,
    shadowOffset: { width: 0, height: 3 },
  },
  detailsPanel: { flexGrow: 0 },
  header: { paddingBottom: 10 },
  breadcrumb: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  statusLine: { paddingBottom: 7, flexDirection: 'row', alignItems: 'center', flexWrap: 'wrap', gap: 8 },
  hostIdentity: { minWidth: 0, flexShrink: 1, flexDirection: 'row', alignItems: 'center', gap: 5 },
  back: {
    minHeight: 44,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 8,
    // Room around the words for the touch ripple.
    paddingHorizontal: 8,
  },
  // The room is taken back outside, so the words stay where they were.
  backFrame: { marginHorizontal: -8 },
  title: { fontSize: 21, letterSpacing: -0.55 },
  location: { flexDirection: 'row', alignItems: 'center', gap: 8, minWidth: 0 },
  hostChip: { flexDirection: 'row', alignItems: 'center', gap: 5, maxWidth: '75%', paddingHorizontal: 7, paddingVertical: 4, borderRadius: 7 },
  folder: { flex: 1 },
  progress: { flexDirection: 'row', alignItems: 'center', gap: 7, paddingHorizontal: 3, paddingVertical: 12 },
  duration: { fontVariant: ['tabular-nums'] },
  identity: {
    flexDirection: 'row',
    alignItems: 'center',
    flexWrap: 'wrap',
    columnGap: 8,
    rowGap: 5,
    marginTop: 7,
  },
  agent: { flexDirection: 'row', alignItems: 'center', gap: 5 },
  model: { flexShrink: 1 },
  offline: { marginTop: 6 },
  usage: { gap: 3, marginTop: 5 },
  usageRow: {
    flexDirection: 'row',
    alignItems: 'flex-start',
    gap: 10,
    paddingVertical: 3,
  },
  usageLabel: { flexDirection: 'row', alignItems: 'center', gap: 5 },
  wrapping: { flexShrink: 1 },
  thread: { paddingTop: 8, paddingBottom: 12 },
  question: {
    marginTop: 14,
    marginBottom: 6,
    borderWidth: 1,
    borderLeftWidth: 3,
    borderRadius: 8,
    paddingHorizontal: 17,
    paddingTop: 17,
    paddingBottom: 16,
    gap: 10,
  },
  questionTitle: { fontSize: 16, letterSpacing: -0.4 },
  choices: { gap: 12 },
  approvalActions: { flexDirection: 'row', flexWrap: 'wrap', gap: 8 },
  approvalHost: { flexDirection: 'row', gap: 6, alignItems: 'center' },
  reviewText: { padding: 10, borderRadius: 7 },
  choice: {
    flexDirection: 'row',
    justifyContent: 'space-between',
    gap: 8,
  },
  choiceText: { flexShrink: 1, textAlign: 'left' },
  stopTask: { alignSelf: 'flex-start', marginTop: 2 },
  loading: { marginTop: 18 },
  unread: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  note: {
    marginTop: 10,
    paddingVertical: 12,
    paddingHorizontal: 14,
    borderRadius: 10,
    overflow: 'hidden',
  },
  // Its rounded ends cut the touch ripple of the button inside to the same shape.
  latestPlace: {
    position: 'absolute',
    bottom: 12,
    alignSelf: 'center',
    borderRadius: 24,
    overflow: 'hidden',
  },
  latest: {
    minHeight: 48,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 6,
    borderWidth: 1,
    borderRadius: 24,
    paddingHorizontal: 15,
  },
  pill: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 5,
    borderRadius: 12,
    paddingHorizontal: 8,
    paddingVertical: 3,
  },
  pillLabel: { flexShrink: 1 },
  dot: { width: 6, height: 6, borderRadius: 3 },
  ring: { borderWidth: 1.5 },
  openRing: {
    width: 12,
    height: 12,
    borderRadius: 6,
    borderRightColor: 'transparent',
  },
  square: { borderRadius: 1 },
});
