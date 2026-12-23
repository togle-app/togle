import React, { memo, useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, Clipboard, Image, Modal, Pressable, StyleSheet, Text, View } from 'react-native';
import { splitQuote } from '../../src/shared/quote';
import { richPreview } from '../../src/shared/rich-text';
import { chatWorkSummary, startsReply } from '../../src/shared/chat-display';
import { checkTerminal, remoteDeliveryLabel, terminalCheckHelp } from '../../src/shared/chat-delivery';
import type { ChatAttachment } from '../../src/shared/remote-attachments';
import { ChatText } from './ChatText';
import { Icon, DeliveryTicks } from './icons';
import { Appear } from './motion';
import { StickyTurn, type TurnPin } from './StickyTurn';
import type { PhoneActivity, PhoneReceipt } from './phone-report';
import { activityKey, type SentMessage } from './sent';
import { Button, useTheme } from './ui';

export { activityKey };

export type LoadPicture = (id: string, signal: AbortSignal, maxBytes?: number) => Promise<string | null>;
type OpenPicture = (attachment: ChatAttachment) => void;
type InlinePictures = ReadonlyMap<string, string | null>;
const INLINE_PICTURE_LIMIT = 4;
const INLINE_PICTURE_BYTES = 1024 * 1024;

/** Start with the latest attachments. Opening an earlier or larger picture loads it on demand. */
function recentPictureIds(activity: PhoneActivity[]): string {
  const ids = new Set<string>();
  for (const entry of activity.slice(-32).reverse()) {
    for (const { picture } of entry.attachments ?? []) {
      if (picture) ids.add(picture);
      if (ids.size === INLINE_PICTURE_LIMIT) return [...ids].join(',');
    }
  }
  return [...ids].join(',');
}

function useInlinePictures(ids: string, load?: LoadPicture): InlinePictures | undefined {
  const cache = useRef<{ load: LoadPicture; pictures: Map<string, string | null> } | undefined>(undefined);
  const [shown, setShown] = useState<{ load: LoadPicture; pictures: InlinePictures }>();
  useEffect(() => {
    if (!load || !ids) {
      cache.current = undefined;
      setShown(undefined);
      return;
    }
    const requested = ids.split(',');
    const previous = cache.current?.load === load ? cache.current.pictures : undefined;
    const pictures = new Map([...(previous ?? [])].filter(([id]) => requested.includes(id)));
    cache.current = { load, pictures };
    const show = () => setShown({ load, pictures: new Map(pictures) });
    show();
    const reading = new AbortController();
    (async () => {
      for (const id of requested) {
        if (reading.signal.aborted) return;
        if (pictures.has(id)) continue;
        const uri = await load(id, reading.signal, INLINE_PICTURE_BYTES).catch(() => null);
        if (reading.signal.aborted) return;
        pictures.set(id, uri);
        show();
      }
    })().catch(() => undefined);
    return () => reading.abort();
  }, [ids, load]);
  return shown?.load === load ? shown?.pictures : undefined;
}

export type Answer = {
  request: string;
  question: string;
  choice: string;
  at: number;
  after?: string;
  phase: 'sending' | 'sent' | 'failed';
  error?: string;
};

const clock = new Intl.DateTimeFormat(undefined, {
  hour: 'numeric',
  minute: '2-digit',
});

function timeOf(at?: number): string {
  return at && at > 946_684_800_000 ? clock.format(at) : '';
}

function placeAnswers(activity: PhoneActivity[], answers: Answer[]) {
  const keys = activity.map(activityKey);
  const before = new Map<number, Answer[]>();
  for (const answer of answers) {
    if (answer.phase === 'failed') continue;
    const anchor = answer.after ? keys.lastIndexOf(answer.after) : -1;
    const matched = activity.some((entry, index) => {
      if (entry.kind !== 'you') return false;
      if (entry.replyTo) return entry.replyTo === answer.request;
      if (index <= anchor) return false;
      const quoted = splitQuote(entry.text);
      return (
        quoted?.quote === answer.question && quoted.reply === answer.choice
      );
    });
    if (matched) continue;
    const later = activity.findIndex(
      entry => entry.at !== undefined && entry.at > answer.at,
    );
    const index =
      anchor >= 0 ? anchor + 1 : later >= 0 ? later : activity.length;
    const group = before.get(index);
    if (group) group.push(answer);
    else before.set(index, [answer]);
  }
  return before;
}

function YouCard({
  text,
  quote,
  at,
  delivery,
  queued,
  attachments,
  openPicture,
  inlinePictures,
  problem,
  onRetry,
  onRemove,
}: {
  text: string;
  quote?: string;
  at?: number;
  /** A clock while it is on its way, one tick when the computer has it, two when the agent's record does. */
  delivery: PhoneReceipt | 'sending' | 'failed';
  queued?: true;
  attachments?: ChatAttachment[];
  openPicture?: OpenPicture;
  inlinePictures?: InlinePictures;
  problem?: string;
  onRetry?(): void;
  onRemove?(): void;
}) {
  const { colors, s } = useTheme();
  const time = timeOf(at);
  const uncertain = delivery === 'failed' && checkTerminal(problem);
  const [showQuote, setShowQuote] = useState(false);
  return (
    <View
      testID="chat-prompt"
      style={[
        styles.prompt,
        delivery === 'failed' && styles.failed,
        { backgroundColor: uncertain ? colors.surface : colors.tint, borderColor: colors.line,
          borderLeftColor: uncertain ? colors.wait : delivery === 'failed' ? colors.danger : colors.accent },
      ]}
    >
      <View style={styles.meta}>
        <Text style={[s.small, { color: uncertain ? colors.wait : colors.accent }]}>You</Text>
        {!!time && <Text style={s.meta}>{time}</Text>}
        <View style={styles.receipt}>
          {delivery === 'failed' ? (
            <Text
              accessibilityLiveRegion="polite"
              style={[s.small, { color: uncertain ? colors.wait : colors.danger }]}
            >
              {remoteDeliveryLabel.unconfirmed}
            </Text>
          ) : (
            queued ? <Text style={s.meta}>Queued</Text> : <DeliveryTicks state={delivery} />
          )}
        </View>
      </View>
      {!!quote && (
        <Pressable accessibilityRole="button" accessibilityLabel={showQuote ? 'Collapse quoted text' : 'Show quoted text'}
          accessibilityState={{ expanded: showQuote }} onPress={() => setShowQuote(value => !value)}>
          <Text selectable={showQuote} numberOfLines={showQuote ? undefined : 2}
            style={[s.meta, styles.quoted, { borderColor: colors.line }]}>{quote}</Text>
        </Pressable>
      )}
      {!!text && <ChatText text={text} prompt />}
      {!!attachments?.length && (
        <View style={styles.attachments}>
          {attachments.map((file, index) => file.picture && openPicture ? (
            <PictureThumb key={index} file={file} uri={inlinePictures?.get(file.picture)} open={openPicture} />
          ) : (
            <Text key={index} style={s.secondary}>{file.name}</Text>
          ))}
        </View>
      )}
      {delivery === 'failed' && (
        <>
          {uncertain ? <Text style={[s.secondary, styles.receiptNotice, { backgroundColor: colors.amber, color: colors.ink }]}>{terminalCheckHelp(false)}</Text>
            : !!problem && <Text style={s.error}>{problem}</Text>}
          <View style={s.actions}>
            {!uncertain && onRetry && <Button title="Try again" onPress={onRetry} />}
            {onRemove && <Button title={uncertain ? 'Dismiss' : 'Remove'} link onPress={onRemove} />}
          </View>
        </>
      )}
    </View>
  );
}

/** Use the clipboard bundled with this native runtime only in response to a tap. */
function ReplyActions({ answer, time, onQuote, close }: { answer: string; time: string; close(): void; onQuote?(text: string): void }) {
  const { colors, s } = useTheme();
  const [status, setStatus] = useState<'Copied' | 'Select text'>();
  useEffect(() => {
    if (!status) return;
    const timer = setTimeout(() => setStatus(undefined), 2000);
    return () => clearTimeout(timer);
  }, [status]);
  const copy = () => {
    try {
      Clipboard.setString(answer);
      setStatus('Copied');
    } catch {
      setStatus('Select text');
    }
  };
  return (
    <View style={[styles.replyActions, { backgroundColor: colors.surface, borderColor: colors.line }]}>
      {!!time && <Text style={s.meta}>{time}</Text>}
      {onQuote && (
        <Pressable accessibilityRole="button" accessibilityLabel="Quote this reply"
          style={styles.replyAction} hitSlop={4} onPress={() => { close(); onQuote(richPreview(answer)); }}>
          <Text style={[s.small, { color: colors.accent }]}>Quote</Text>
        </Pressable>
      )}
      <Pressable accessibilityRole="button" accessibilityLabel={status ?? 'Copy the answer'}
        style={styles.replyAction} hitSlop={4} onPress={copy}>
        <Text accessibilityLiveRegion="polite" style={[s.small, { color: colors.accent }]}>{status ?? 'Copy'}</Text>
      </Pressable>
    </View>
  );
}

function Activity({ steps }: { steps: string[] }) {
  const { colors, s } = useTheme();
  const [open, setOpen] = useState(false);
  return (
    <View testID="chat-work" style={styles.work}>
      <Pressable accessibilityRole="button" accessibilityLabel="Activity"
        accessibilityState={{ expanded: open }} style={styles.activityToggle}
        onPress={() => setOpen(value => !value)}>
        <Icon name={open ? 'down' : 'right'} size={13} color={colors.muted} />
        <Text style={s.small}>Activity</Text>
      </Pressable>
      {open && steps.map((text, index) => {
        const { count, detail } = chatWorkSummary(text);
        return <Text key={index} selectable style={s.secondary}>
          {count ? <><Text style={s.semibold}>{count}</Text>{' · ' + detail}</> : text}
        </Text>;
      })}
    </View>
  );
}

const Message = memo(function HostMessage({ entry, agent, answer, onQuote, openPicture, inlinePictures }: {
  entry: PhoneActivity; agent?: string; answer?: string; onQuote?(text: string): void;
  openPicture?: OpenPicture; inlinePictures?: InlinePictures;
}) {
  const { colors } = useTheme();
  const [options, setOptions] = useState(false);
  if (entry.kind === 'you') {
    const quoted = splitQuote(entry.text);
    return (
      <YouCard
        text={quoted?.reply ?? entry.text}
        quote={quoted?.quote}
        at={entry.at}
        delivery={entry.delivery ?? 'sent'}
        queued={entry.queued}
        attachments={entry.attachments}
        openPicture={openPicture}
        inlinePictures={inlinePictures}
      />
    );
  }
  return (
    <View testID="chat-agent" style={[styles.reply,{backgroundColor:colors.raised}]} accessibilityHint={agent}>
      <ChatText text={entry.text} />
      {!!answer && (
        <Pressable accessibilityRole="button" accessibilityLabel="Message options"
          accessibilityState={{ expanded: options }} style={styles.more}
          onPress={() => setOptions(value => !value)}>
          <Icon name="more" color={colors.muted} size={18} />
        </Pressable>
      )}
      {!!answer && options && (
        <ReplyActions answer={answer} time={timeOf(entry.at)} onQuote={onQuote} close={() => setOptions(false)} />
      )}
    </View>
  );
});

type HistoryProps = {
  pin?: TurnPin;
  activity: PhoneActivity[];
  answers: Answer[];
  agent?: string;
  onQuote?(text: string): void;
};

type ThreadItem = {
  key: string;
  yours: boolean;
  moves: boolean;
  heading?: { summary: string; delivery: PhoneReceipt | 'sending' };
  node: React.ReactNode;
};

const History = memo(function HostConversation({
  pin,
  activity,
  answers,
  agent,
  onQuote,
  openPicture,
  inlinePictures,
}: HistoryProps & { openPicture?: OpenPicture; inlinePictures?: InlinePictures }) {
  const receipts = placeAnswers(activity, answers);
  const items: ThreadItem[] = [];
  const addAnswers = (position: number) => {
    for (const answer of receipts.get(position) ?? []) {
      items.push({
        key: 'answer:' + answer.request,
        heading: { summary: answer.choice, delivery: answer.phase === 'sending' ? 'sending' : 'sent' },
        yours: true,
        moves: true,
        node: (
          <YouCard
            text={answer.choice}
            quote={answer.question}
            at={answer.at}
            delivery={answer.phase === 'sending' ? 'sending' : 'sent'}
          />
        ),
      });
    }
  };
  // Keep one activity disclosure per turn. An answered question also starts a turn.
  let steps: string[] = [];
  let firstStep = '';
  let atStep = 0;
  const addActivity = () => {
    if (!steps.length) return;
    items.splice(atStep, 0, { key: 'steps:' + firstStep, yours: false, moves: true, node: <Activity steps={steps} /> });
    steps = [];
  };
  activity.forEach((entry, index) => {
    if (entry.kind === 'you' || receipts.has(index)) addActivity();
    addAnswers(index);
    if (entry.kind === 'work') {
      if (!steps.length) {
        atStep = items.length;
        firstStep = entry.id === undefined ? 'at:' + index : activityKey(entry);
      }
      steps.push(entry.text);
      return;
    }
    let answer: string | undefined;
    if (entry.kind === 'agent' && (receipts.has(index) || startsReply(activity[index - 1]))) {
      let end = index + 1;
      while (activity[end]?.kind === 'agent' && !receipts.has(end)) end++;
      answer = activity.slice(index, end).map(part => part.text).join('\n\n');
    }
    const message = <Message entry={entry} agent={agent} answer={answer} onQuote={onQuote}
      openPicture={openPicture} inlinePictures={entry.attachments?.length ? inlinePictures : undefined} />;
    items.push({
      key: entry.id === undefined ? 'at:' + index : activityKey(entry),
      yours: entry.kind === 'you',
      moves: entry.kind !== 'you',
      heading: entry.kind === 'you' && !entry.queued ? {
        summary: (splitQuote(entry.text)?.reply ?? entry.text).replace(/\s+/g, ' ').trim() || entry.attachments?.[0]?.name || '',
        delivery: entry.delivery ?? 'sent',
      } : undefined,
      node: message,
    });
  });
  addActivity();
  addAnswers(activity.length);
  return <ThreadRows pin={pin} items={items} hasActivity={activity.length > 0} />;
});

/** Keep host rows independent of the composer and of retry handlers for messages from this phone. */
export function ChatThread({
  pin,
  activity,
  answers,
  agent,
  onQuote,
  sent,
  onRetry,
  onRemove,
  loadPicture,
}: HistoryProps & {
  sent?: SentMessage[];
  onRetry?(message: SentMessage): void;
  onRemove?(message: SentMessage): void;
  loadPicture?: LoadPicture;
}) {
  const [picture, setPicture] = useState<ChatAttachment>();
  const recent = useMemo(() => recentPictureIds(activity), [activity]);
  const inline = useInlinePictures(recent, loadPicture);
  useEffect(() => {
    if (!loadPicture) setPicture(undefined);
  }, [loadPicture]);
  const outgoing: ThreadItem[] = (sent ?? []).map(message => ({
    key: 'sent:' + message.id,
    heading: message.phase === 'sending' || message.phase === 'sent'
      ? { summary: message.text.replace(/\s+/g, ' ').trim(), delivery: message.phase }
      : undefined,
    yours: true,
    moves: true,
    node: (
      <YouCard
        text={message.text}
        quote={message.quote}
        at={message.at}
        delivery={
          message.phase === 'sending' || message.phase === 'failed'
            ? message.phase
            : 'sent'
        }
        problem={message.error}
        onRetry={onRetry && (() => onRetry(message))}
        onRemove={onRemove && (() => onRemove(message))}
      />
    ),
  }));
  const hasHistory =
    activity.length > 0 || answers.some(answer => answer.phase !== 'failed');
  return (
    <>
      <History pin={pin} activity={activity} answers={answers} agent={agent} onQuote={onQuote} openPicture={loadPicture ? setPicture : undefined} inlinePictures={inline} />
      <ThreadRows pin={pin} items={outgoing} followsHistory={hasHistory} />
      {picture?.picture && loadPicture && (
        <PicturePreview key={picture.picture} name={picture.name} id={picture.picture}
          preview={inline?.get(picture.picture) ?? undefined}
          pending={recent.split(',').includes(picture.picture) && !inline?.has(picture.picture)}
          loadPicture={loadPicture} close={() => setPicture(undefined)} />
      )}
    </>
  );
}

function PictureThumb({ file, uri, open }: { file: ChatAttachment; uri?: string | null; open: OpenPicture }) {
  const { colors } = useTheme();
  const [broken, setBroken] = useState<string>();
  const title = `View ${file.name}`;
  if (!uri || broken === uri) return <Button title={title} link onPress={() => open(file)} />;
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={title} onPress={() => open(file)}
      style={[styles.pictureThumb, { backgroundColor: colors.surface, borderColor: colors.line }]}>
      <Image testID="chat-picture-thumbnail" accessible={false} source={{ uri }} style={styles.pictureThumbImage}
        resizeMode="contain" onError={() => setBroken(uri)} />
    </Pressable>
  );
}

function PicturePreview({ name, id, preview, pending, loadPicture, close }: {
  name: string; id: string; preview?: string; pending: boolean; loadPicture: LoadPicture; close(): void;
}) {
  const { colors, s } = useTheme();
  const [uri, setUri] = useState<string | null>();
  const [failed, setFailed] = useState(false);
  const source = failed ? null : preview ?? uri;
  useEffect(() => {
    if (preview || pending) return;
    const reading = new AbortController();
    loadPicture(id, reading.signal).then(
      value => { if (!reading.signal.aborted) setUri(value); },
      () => { if (!reading.signal.aborted) setUri(null); },
    );
    return () => reading.abort();
  }, [id, loadPicture, pending, preview]);
  return (
    <Modal onRequestClose={close} testID="chat-picture">
      <View style={[styles.picturePage, { backgroundColor: colors.bg }]}>
        <View style={styles.pictureHeading}>
          <Text style={[s.text, s.grow]} numberOfLines={1}>{name}</Text>
          <Button title="Close" link onPress={close} />
        </View>
        {source ? (
          <Image source={{ uri: source }} style={s.grow} resizeMode="contain" accessibilityLabel={name} onError={() => setFailed(true)} />
        ) : source === undefined ? (
          <ActivityIndicator accessibilityLabel="Loading picture" color={colors.accent} />
        ) : (
          <Text style={s.secondary} accessibilityLiveRegion="polite">Could not load this picture.</Text>
        )}
      </View>
    </Modal>
  );
}

function ThreadRows({
  pin,
  items,
  hasActivity = false,
  followsHistory = false,
}: {
  items: ThreadItem[];
  pin?: TurnPin;
  hasActivity?: boolean;
  followsHistory?: boolean;
}) {
  // What is there when the conversation first shows, or when the computer's record first arrives, is simply there.
  // What comes after settles in: a reply, a work line, a message written here. A line of yours from the record takes
  // the place of its own card without a movement. Each line is decided once, when it first shows, and only a line
  // that moves gets a moving frame around it.
  const firstDraw = useRef(true);
  const arrived = useRef(hasActivity);
  const [decided] = useState(() => new Map<string, boolean>());
  const settles = (item: ThreadItem) => {
    let moving = decided.get(item.key);
    if (moving === undefined) {
      moving =
        item.moves && !firstDraw.current && (item.yours || arrived.current);
      decided.set(item.key, moving);
    }
    return moving;
  };
  const shown = new Set(items.map(item => item.key));
  useEffect(() => {
    firstDraw.current = false;
    if (hasActivity) arrived.current = true;
    for (const key of [...decided.keys()])
      if (!shown.has(key)) decided.delete(key);
  });
  const row = (item: ThreadItem) => settles(item)
    ? <Appear key={item.key} rise={item.yours ? 14 : 6}>{item.node}</Appear>
    : <React.Fragment key={item.key}>{item.node}</React.Fragment>;
  const content: React.ReactNode[] = [];
  for (let index = 0; index < items.length; index++) {
    const item = items[index];
    if (item.yours && (followsHistory || index > 0))
      content.push(<View key={'space:' + item.key} style={styles.turn} />);
    if (!pin || !item.heading) {
      content.push(row(item));
      continue;
    }
    const replies: React.ReactNode[] = [];
    while (index + 1 < items.length && !items[index + 1].yours) replies.push(row(items[++index]));
    content.push(
      <StickyTurn key={item.key} pin={pin} heading={row(item)} summary={item.heading.summary}
        receipt={<DeliveryTicks state={item.heading.delivery} />}>
        {replies}
      </StickyTurn>,
    );
  }
  return <>{content}</>;
}

const styles = StyleSheet.create({
  failed: { borderWidth: 1, borderLeftWidth: 3 },
  prompt: {
    alignSelf: 'flex-end',
    maxWidth: '93%',
    borderRadius: 18,
    gap: 4,
    paddingVertical: 9,
    paddingHorizontal: 12,
  },
  meta: {
    flexDirection: 'row',
    flexWrap: 'wrap',
    alignItems: 'center',
    gap: 8,
  },
  receipt: { marginLeft: 'auto' },
  receiptNotice: { padding: 10, borderRadius: 6, marginTop: 4 },
  quoted: { paddingLeft: 9, borderLeftWidth: 2 },
  attachments: { flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: 8, marginTop: 4 },
  pictureThumb: { width: 192, maxWidth: '100%', height: 112, borderWidth: 1, borderRadius: 7, overflow: 'hidden' },
  pictureThumbImage: { width: '100%', height: '100%' },
  reply: { alignSelf: 'flex-start', maxWidth: '96%', borderRadius: 18, gap: 6,
    paddingVertical: 11, paddingLeft: 13, paddingRight: 38 },
  more: { position: 'absolute', top: 2, right: 0, width: 40, height: 40, alignItems: 'center', justifyContent: 'center' },
  replyActions: { alignSelf: 'flex-end', borderRadius: 10, borderWidth: 1, paddingHorizontal: 12,
    flexDirection: 'row', flexWrap: 'wrap', alignItems: 'center', gap: 10, marginRight: -30 },
  replyAction: { minWidth: 48, minHeight: 40, alignItems: 'center', justifyContent: 'center' },
  work: { gap: 4 },
  activityToggle: { flexDirection: 'row', alignItems: 'center', gap: 6, alignSelf: 'flex-start', minHeight: 36 },
  turn: { height: 16 },
  picturePage: { flex: 1, padding: 16, gap: 12 },
  pictureHeading: { flexDirection: 'row', alignItems: 'center', gap: 12 },
});
