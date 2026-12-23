import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Animated,
  Linking,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  useWindowDimensions,
  View,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
} from 'react-native';
import { canReopenChat, chatContinueToken, deviceUpdateInstructions } from '../../src/shared/reach';
import { needsTerminalDecision, sessionStatus, terminalDecisionText } from '../../src/shared/session-status';
import { connectorSignIn, declineOnly, signInChoices } from '../../src/shared/connector-signin';
import { cleanQuote, replyWords, splitQuote } from '../../src/shared/quote';
import { approvalConfirmation, type ApprovalChoice } from '../../src/shared/remote-approval';
import { ApprovalCard, useApproval } from './Approval';
import { mobileProduct } from './brand';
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
import { agentName, Icon } from './icons';
import { upgradeProblem } from '../../src/shared/agent-upgrade';
import { promptPreview } from '../../src/shared/phone-report';
import { chatTurnStatus, isPlainBrief } from '../../src/shared/chat-display';
import { SessionBar } from './SessionBar';
import { ReviewActions, ReviewHeader, ReviewHeading, TypingDots, useCompletion, type TaskReview } from './TaskReview';
import { Appear, useStill } from './motion';
import { TaskStateMark } from './TaskStateMark';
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
  wordsOf,
} from './ui';

export type ChangeSent = (
  update: (sent: SentMessage[]) => SentMessage[],
) => void;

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
  return (
    <View style={[styles.pill, { backgroundColor: fill }]}>
      <TaskStateMark state={state} ink={ink} active={active} size={12}/>
      <Text style={[s.tiny, styles.pillLabel, { color: ink }]} accessibilityLiveRegion={announce ? 'polite' : undefined}>{label}</Text>
    </View>
  );
}

function SessionInfo({ host, details, updatedAt }: {
  host: Device;
  details?: PhoneSessionReport;
  updatedAt?: number;
}) {
  const { s, colors } = useTheme();
  const { fontScale } = useWindowDimensions();
  const model = details?.model;
  const limits = host.agentUsage === false ? undefined : details?.usage.limits;
  // Both captions take the room of the longer one, so the readings line up.
  const caption = { width: Math.round(104 * Math.min(fontScale, 1.6)) };
  return (
      <View>
        {!!model && <Text style={s.meta}>{model}</Text>}
        <SessionUpdated at={updatedAt} />
        {!host.online && (
          <Text style={[s.meta, styles.offline]}>
            {host.updateRequired ? deviceUpdateInstructions(host.role, mobileProduct()) : host.name + ' is offline.'}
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
  );
}

const EMPTY_ACTIVITY: PhoneActivity[] = [];
const THREAD_INSET = 12;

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
    return `Check remote control on ${host.name} with ${mobileProduct().command} setup. Then check this phone in Settings → Devices on the managing computer.`;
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
  onTerminal,
  onChatView,
  review,
  onMakeTask,
  terminal,
  terminalShown = !!terminal,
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
  /** Shows the agent's own screen. Missing where this phone may not look at it, or cannot show it. */
  onTerminal?(): void;
  onChatView?(): void;
  review?: TaskReview;
  onMakeTask?(): void;
  terminal?: React.ReactNode;
  terminalShown?: boolean;
}) {
  const { s, colors } = useTheme();
  const keyboard = useKeyboardSpace();
  const still = useStill();
  const completion = useCompletion(review);
  const { width, height, fontScale } = useWindowDimensions();
  const compactHeader = width < 600 || width > height || height < 620 || fontScale > 1.35 || keyboard.space > 0;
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
  const offset = useMemo(() => new Animated.Value(0), [place]);
  const [viewportHeight, setViewportHeight] = useState(0);
  const pin = useMemo(() => ({
    offset, maxHeight: Math.min(136, viewportHeight / 3), background: colors.surface,
  }), [offset, viewportHeight, colors.surface]);
  const previousScroll = useRef<{
    content: number;
    viewport: number;
    y: number;
  }>(undefined);
  const dragging = useRef(false);
  const followsLatest = useRef(true);
  const [away, setAway] = useState(false);
  const positionThread = useCallback(() => {
    const { content, viewport } = measured.current;
    if (!active || !viewport) return;
    const end = Math.max(0, content - viewport);
    if (followsLatest.current && !dragging.current) {
      // A resize or a shorter transcript can move the end without a scroll event.
      offset.setValue(end);
      if (content) scroll.current?.scrollToEnd({ animated: false });
    } else if (previousScroll.current && previousScroll.current.y > end) {
      offset.setValue(end);
    }
  }, [active, offset]);
  useEffect(() => {
    if (!active) return;
    dragging.current = false;
    previousScroll.current = undefined;
    followsLatest.current = true;
    setAway(false);
    positionThread();
  }, [active, positionThread]);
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
  const serverCodex = host.role === 'server' && task?.agent === 'Codex';
  const needsReplyPermission = !canReply || host.phoneAccessViaManager === 'view' || host.phoneAccessViaManager === 'control';
  const queueBeforeSend = !host.updateRequired && !!onQueueReply && (!canSend || queuedReplies.some(reply => reply.state !== 'failed'));
  const currentAnswer = answers.find(answer => answer.request === request?.id);
  const pending =
    currentSnapshot &&
    request &&
    (!currentAnswer || currentAnswer.phase === 'failed')
      ? request
      : undefined;
  const approval = useApproval(host, task, canReply && onChat ? act : undefined);
  const app = pending && canReply && task?.state === 'waiting' ? connectorSignIn(pending.appSignIn) : undefined;
  const [openedApp, setOpenedApp] = useState<string>();
  const [linkFailure, setLinkFailure] = useState<string>();
  const handBack = currentSnapshot && !!task && needsTerminalDecision(task, !!pending || !!currentAnswer || !!approval.review);
  // The host may share the wording without granting a mobile answer action,
  // for example when Codex expects free text in its own prompt.
  const prompt = pending?.question ?? (handBack && !host.updateRequired
    ? task?.pending.find(item => item.kind === 'question' && !item.appSignIn && item.question)?.question
    : undefined);
  const decline = canReply && declineOnly(pending?.choices);
  const canCompose = !handBack && !app && !decline && (canSend || queueBeforeSend);
  const openApp = () => {
    if (!app || !pending) return;
    setLinkFailure(undefined);
    void Linking.openURL(app.url).then(() => setOpenedApp(pending.id), () => setLinkFailure(pending.id));
  };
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
  const displayed = useMemo(() => {
    const preview = !visibleSent.length ? promptPreview(details) : undefined;
    return preview ? [preview, ...activity] : activity;
  }, [details, activity, visibleSent.length]);
  // Only the original, plain request can be folded into the task heading.
  const first = displayed[0];
  const brief = review && !details?.history?.earlier && first?.kind === 'you' &&
    isPlainBrief(first.text) && first.delivery !== 'sent' && !first.attachments?.length && !first.queued && !answers.length &&
    !splitQuote(first.text) ? first.text : undefined;
  const messages = useMemo(() => brief ? displayed.slice(1) : displayed, [brief, displayed]);
  // A message the record shows now has no card of its own any more, for good.
  useEffect(() => {
    if (waitingSent !== sentHere)
      changeSentHere(list => unplaced(list, activity, queue));
  }, [waitingSent, sentHere, changeSentHere, activity, queue]);
  const lastEntry = activity.at(-1);
  // A waiting question already has its own card. An overview-only host cannot
  // tell whether the agent has started a reply, even when it reports Working.
  const progress = active && !terminalShown && !review?.row.item.done && currentSnapshot && host.phoneReports && !host.updateRequired && !unread &&
    task && !task.turnOver && !task.waitingOn && !task.setup &&
    (details?.progress || ((!!activity.length || !!visibleSent.length) && !pending && !handBack && !approval.request)) &&
    chatTurnStatus(task.state, details?.progress, lastEntry?.kind === 'agent' && !visibleSent.length);
  const sessionTitle = task?.title ?? title;
  const update = task?.state === 'failed' && upgradeProblem(task.key.split(':')[0], task.line);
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

  const trackPosition = useCallback(({
    nativeEvent,
  }: NativeSyntheticEvent<NativeScrollEvent>) => {
    const { contentSize, layoutMeasurement, contentOffset } = nativeEvent;
    if (!active || !layoutMeasurement.height) return;
    const content = contentSize.height;
    const viewport = layoutMeasurement.height;
    const y = Math.max(0, Math.min(contentOffset.y, content - viewport));
    // When the last heading unmounts, a native Animated.event can stay bound
    // to its detached node. Drive the pins from the same bounded position we
    // use to follow replies, even after all the visible turns are replaced.
    offset.setValue(y);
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
  }, [active, offset]);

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

  function decideApproval(choice: ApprovalChoice) {
    setActionError('');
    approval.decide(choice);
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

  const questionCard = prompt && !app ? (
    <Appear on={opened.current} testID="chat-question" style={card}>
      <Text style={s.small}>{`On ${host.name}`}</Text>
      <Text
        accessibilityRole="header"
        selectable
        style={[s.h2, styles.questionTitle]}
      >
        {prompt}
      </Text>
      {pending && canReply ? (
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
      ) : !handBack && (
        <Text style={s.secondary}>
          {'Continue on ' + host.name}
        </Text>
      )}
      <ErrorMessage message={error ?? ''} />
    </Appear>
  ) : null;
  const approvalCard = approval.decision?.state === 'confirmed' ? (
    <Text style={s.secondary} accessibilityLiveRegion="polite">
      {approvalConfirmation(approval.decision.choice, host.name)}
    </Text>
  ) : approval.request ? (
    <Appear on={opened.current} testID="chat-approval" style={card}>
      <ApprovalCard host={host} request={approval.request} decision={approval.decision}
        busy={approval.busy} onDecide={decideApproval} />
    </Appear>
  ) : null;
  const signInCard = app && pending && !host.updateRequired ? (
    <View testID="app-sign-in" style={[styles.decision,{paddingHorizontal:side, borderColor:colors.line}]}>
      <View style={styles.decisionInfo}>
        <Text style={s.strong} accessibilityRole="header" accessibilityLiveRegion="polite">
          {openedApp === pending.id ? `Finish signing in to ${app.app}, then confirm here to let Codex retry.`
            : `Codex needs ${app.app}. ${!review && task?.yolo?.enabled ? 'YOLO can’t sign you in. ' : ''}Use this session’s account on chatgpt.com.`}
        </Text>
        {linkFailure === pending.id && <Text selectable style={s.secondary}>Open {app.url} in your browser.</Text>}
        {!!error && <ErrorMessage message={error}/>}
      </View>
      {(openedApp === pending.id || linkFailure === pending.id) && <Button primary title={signInChoices[0]}
        testID="app-sign-in-continue" onPress={() => onReply(0, lastEntry ? activityKey(lastEntry) : undefined)}/>}
      <Button primary={openedApp !== pending.id} testID="open-app-sign-in"
        title={openedApp === pending.id ? 'Open again' : `Sign in to ${app.app}`} onPress={openApp}/>
      <Button title={signInChoices[1]} testID="app-sign-in-skip" onPress={() => onReply(1, lastEntry ? activityKey(lastEntry) : undefined)}/>
    </View>
  ) : null;

  // A host can share decisions without sharing a terminal. An unassigned
  // session has no task to return to, so keep its pending action reachable.
  const showDecision = terminalShown && !review && !onTerminal &&
    !!(questionCard || approvalCard || signInCard);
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
        {review && !terminalShown ? <ReviewHeader review={review} completion={completion} onBack={onBack}/> :
        <SessionBar host={host} task={task} agent={displayName} side={side} active={active}
          title={sessionTitle} compact={compactHeader} wide={width >= 600 && fontScale < 1.4} onBack={onBack} terminal={terminalShown}
          status={<StatusPill task={task} online={host.online} active={active} announce />}
          onTerminal={onTerminal} onChatView={onChatView} onMakeTask={onMakeTask} send={canReply && onChat ? act : undefined}>
          <SessionInfo host={host} details={details} updatedAt={updatedAt} />
        </SessionBar>}
        {/* Both views keep their measurements, scroll offset and draft when switching modes. */}
        <View style={s.grow}>
        {!!terminal && <View style={terminalShown ? s.grow : styles.away}
          pointerEvents={terminalShown ? 'auto' : 'none'} accessibilityElementsHidden={!terminalShown}
          importantForAccessibility={terminalShown ? 'auto' : 'no-hide-descendants'}>
          {showDecision ? (
            <ScrollView testID="session-decision" contentContainerStyle={{padding:side, gap:12}}>
              {questionCard}
              {approvalCard}
              {signInCard}
            </ScrollView>
          ) : terminal}
        </View>}
        <View style={terminalShown ? styles.away : s.grow}
          pointerEvents={terminalShown ? 'none' : 'auto'} accessibilityElementsHidden={terminalShown}
          importantForAccessibility={terminalShown ? 'no-hide-descendants' : 'auto'}>
        <View style={s.grow}>
          <Animated.ScrollView
            ref={scroll}
            removeClippedSubviews={false}
            style={s.grow}
            onScroll={trackPosition}
            onScrollBeginDrag={() => {
              dragging.current = true;
            }}
            onScrollEndDrag={event => {
              trackPosition(event);
              dragging.current = false;
            }}
            scrollEventThrottle={16}
            keyboardShouldPersistTaps="handled"
            nestedScrollEnabled
            onLayout={event => {
              measured.current.viewport = event.nativeEvent.layout.height;
              setViewportHeight(measured.current.viewport);
              positionThread();
            }}
            onContentSizeChange={(_width, contentHeight) => {
              measured.current.content = contentHeight;
              positionThread();
            }}
          >
            <View
              style={[styles.thread, { paddingHorizontal: side }]}
              testID="session-conversation"
            >
              {review && <ReviewHeading row={review.row} active={active && !terminalShown} brief={brief}/>}
              {details?.history?.earlier ? (
                <>
                  <Button title={readingEarlier ? 'Reading earlier messages…' : 'Show earlier'}
                    link disabled={!loadEarlier || readingEarlier} testID="chat-show-earlier" onPress={showEarlier} />
                  {earlierProblem ? (
                    <Text style={s.secondary} accessibilityLiveRegion="polite">{earlierProblem}</Text>
                  ) : null}
                </>
              ) : null}
              {update && <Text style={s.secondary} accessibilityLiveRegion="polite">
                {update} Open this session on your managing computer to update the agent on {host.name}. Your message hasn’t been resent.
              </Text>}
              {!update && !progress && !activity.length && !!task?.line && (!review || !task.mine) && (
                <Text selectable style={s.message}>
                  {task.line}
                </Text>
              )}
              <ChatThread
                pin={review ? undefined : pin}
                activity={messages}
                answers={answers}
                agent={displayName}
                sent={visibleSent}
                loadPicture={loadPicture}
                onQuote={canCompose && changeDraft && !host.updateRequired ? quoteReply : undefined}
                onRetry={canSend ? sendAgain : undefined}
                onRemove={forget}
              />
              {progress ? (
                <View testID="agent-progress" style={styles.progress}>
                  {review ? <TypingDots animate={!still && task?.state === 'working'}/> : task?.state === 'working' && !still
                    ? <ActivityIndicator color={colors.accent} size="small" accessible={false} />
                    : <Text style={s.secondary} accessible={false}>•••</Text>}
                  <Text style={[s.secondary, s.grow]} accessibilityLiveRegion="polite">{progress}</Text>
                </View>
              ) : null}
              {onCancelReply && queuedReplies.length ? (
                <QueuedReplies replies={queuedReplies} deviceName={() => host.name} onRemove={onCancelReply} />
              ) : null}
              {confirmation && (
                <Text accessibilityLiveRegion="polite" style={s.secondary}>
                  {confirmation.delivery === 'queued' ? `Reply queued on ${host.name}.` : `Queued reply sent to ${host.name}.`}
                </Text>
              )}
              {questionCard ? !showDecision && questionCard : (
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
                  {!showDecision && approvalCard}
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
                    !progress &&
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
              {review && <ReviewActions row={review.row} completion={completion}/>}
            </View>
          </Animated.ScrollView>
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
        {host.updateRequired || app || decline || review?.row.item.done ? null : handBack ? (
          <View testID="session-hand-back" style={[styles.decision, {paddingHorizontal:side, borderColor:colors.line}]}>
            <View style={styles.decisionInfo}>
              <Text style={s.strong} accessibilityRole="header" accessibilityLiveRegion="polite">
                {onTerminal ? terminalDecisionText(displayName, prompt ? 'an answer' : task?.waitingFor, !review && task?.yolo?.enabled) : 'Continue on ' + host.name}
              </Text>
              {!onTerminal && <Text style={s.secondary}>{displayName + ' is waiting for an answer there.'}</Text>}
              {!!actionError && <ErrorMessage message={actionError}/>}
            </View>
            {onTerminal && <Button primary testID="answer-in-terminal" title={review ? "Open agent" : "Open Terminal"} onPress={onTerminal}/>}
            {stopInCard && <Button title={stopping ? 'Stopping…' : 'Stop task'} danger disabled={stopping} onPress={stopTask}/>}
          </View>
        ) : canCompose ? (
          <ChatDock
            review={!!review}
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
          <ReplyNotice icon={deviceIcon} title="Saved conversation"
            detail={serverCodex ? 'Reopen this conversation in Chat and Terminal.' : `Continue this session on ${host.name} to reply here.`} side={side}>
            {!!actionError && <ErrorMessage message={actionError} />}
            <Button title={opening === continueToken ? 'Opening…' : serverCodex ? 'Continue' : 'Continue session'} disabled={opening === continueToken}
              style={styles.continueButton} onPress={continueSession} />
          </ReplyNotice>
        ) : !task.mine && task.canRead ? (
          <ReplyNotice
            icon="lock"
            title="Read-only conversation"
            detail={task.state === 'working' || task.state === 'waiting'
              ? `This session is still open on ${host.name}. Reply there.`
              : serverCodex && canReopenChat(task)
                ? `On the managing computer, check this phone’s Chat and Terminal access to ${host.name} and the Codex sign-in.`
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
        ) : (
          <ReplyNotice
            icon={deviceIcon}
            title={`Reply on ${host.name}`}
            side={side}
          />
        )}
        </View>
        </View>
        {!showDecision && signInCard}
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  progress: { flexDirection: 'row', alignItems: 'flex-start', gap: 10, paddingVertical: 6 },
  decision: { flexDirection: 'row', flexWrap:'wrap', alignItems:'center', gap:8, paddingVertical:10, borderTopWidth: StyleSheet.hairlineWidth },
  decisionInfo: { flexGrow: 1, flexBasis: 220, flexShrink: 1, gap: 4 },
  continueButton: { alignSelf: 'flex-start', marginTop: 8 },
  screen: { flex: 1, width: '100%', maxWidth: 820, alignSelf: 'center' },
  column: { borderLeftWidth: 1, borderRightWidth: 1 },
  away: { ...StyleSheet.absoluteFill, opacity: 0 },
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
  thread: { paddingVertical: THREAD_INSET },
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

});
