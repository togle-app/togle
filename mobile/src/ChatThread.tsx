import React, { memo, useEffect, useRef, useState } from 'react';
import { ActivityIndicator, Image, Modal, StyleSheet, Text, View } from 'react-native';
import type { ChatAttachment } from '../../src/shared/remote-attachments';
import { ChatText } from './ChatText';
import { AgentMark, DeliveryTicks } from './icons';
import { Appear } from './motion';
import type { PhoneActivity, PhoneReceipt } from './phone-report';
import { activityKey, type SentMessage } from './sent';
import { Button, useTheme } from './ui';

export { activityKey };

export type LoadPicture = (id: string, signal: AbortSignal) => Promise<string | null>;
type OpenPicture = (attachment: ChatAttachment) => void;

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

function splitQuote(message: string) {
  const quoted = /^Replying to “([^”]+)”:? ?([\s\S]*)$/.exec(message.trim());
  const reply = quoted?.[2].trim();
  return quoted && reply ? { quote: quoted[1], reply } : undefined;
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
  problem?: string;
  onRetry?(): void;
  onRemove?(): void;
}) {
  const { colors, s } = useTheme();
  const time = timeOf(at);
  return (
    <View
      testID="chat-prompt"
      style={[
        styles.prompt,
        { backgroundColor: colors.bg, borderColor: colors.line },
      ]}
    >
      <View style={styles.meta}>
        <Text style={s.small}>You</Text>
        {!!time && <Text style={s.meta}>{time}</Text>}
        <View style={styles.receipt}>
          {delivery === 'failed' ? (
            <Text
              accessibilityLiveRegion="polite"
              style={[s.small, { color: colors.danger }]}
            >
              Delivery unconfirmed
            </Text>
          ) : (
            queued ? <Text style={s.meta}>Queued</Text> : <DeliveryTicks state={delivery} />
          )}
        </View>
      </View>
      {!!quote && (
        <Text
          selectable
          style={[s.secondary, styles.quoted, { borderColor: colors.line }]}
        >
          {quote}
        </Text>
      )}
      {!!text && <ChatText text={text} />}
      {attachments?.map((file, index) => file.picture && openPicture ? (
        <Button key={index} title={`View ${file.name}`} link onPress={() => openPicture(file)} />
      ) : (
        <Text key={index} style={s.secondary}>{file.name}</Text>
      ))}
      {delivery === 'failed' && (
        <>
          {!!problem && <Text style={s.error}>{problem}</Text>}
          <View style={s.actions}>
            {onRetry && <Button title="Try again" onPress={onRetry} />}
            {onRemove && <Button title="Remove" link onPress={onRemove} />}
          </View>
        </>
      )}
    </View>
  );
}

const Message = memo(function HostMessage({ entry, agent, openPicture }: { entry: PhoneActivity; agent?: string; openPicture?: OpenPicture }) {
  const { s } = useTheme();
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
      />
    );
  }
  if (entry.kind === 'work') {
    // The computer sends "2 steps: read 1 file, ran 1 command".
    const steps = /^(\d+ steps?): (.+)$/.exec(entry.text);
    return (
      <View testID="chat-work" style={styles.work}>
        <Text style={s.secondary}>
          {steps ? (
            <>
              <Text style={s.semibold}>{steps[1]}</Text>
              {' · ' + steps[2]}
            </>
          ) : (
            entry.text
          )}
        </Text>
      </View>
    );
  }
  const time = timeOf(entry.at);
  return (
    <View testID="chat-agent" style={styles.reply}>
      {(!!agent || !!time) && (
        <View style={styles.author}>
          {!!agent && <AgentMark agent={agent} size={19} bare />}
          {!!agent && <Text style={s.small}>{agent}</Text>}
          {!!time && <Text style={s.meta}>{time}</Text>}
        </View>
      )}
      <ChatText text={entry.text} />
    </View>
  );
});

type HistoryProps = {
  activity: PhoneActivity[];
  answers: Answer[];
  agent?: string;
};

type ThreadItem = {
  key: string;
  yours: boolean;
  moves: boolean;
  node: React.ReactNode;
};

const History = memo(function HostConversation({
  activity,
  answers,
  agent,
  openPicture,
}: HistoryProps & { openPicture?: OpenPicture }) {
  const receipts = placeAnswers(activity, answers);
  const items: ThreadItem[] = [];
  const addAnswers = (position: number) => {
    for (const answer of receipts.get(position) ?? []) {
      items.push({
        key: 'answer:' + answer.request,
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
  activity.forEach((entry, index) => {
    addAnswers(index);
    items.push({
      key: entry.id === undefined ? 'at:' + index : activityKey(entry),
      yours: entry.kind === 'you',
      moves: entry.kind !== 'you',
      node: <Message entry={entry} agent={agent} openPicture={openPicture} />,
    });
  });
  addAnswers(activity.length);
  return <ThreadRows items={items} hasActivity={activity.length > 0} />;
});

/** Keep host rows independent of the composer and of retry handlers for messages from this phone. */
export function ChatThread({
  activity,
  answers,
  agent,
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
  useEffect(() => {
    if (!loadPicture) setPicture(undefined);
  }, [loadPicture]);
  const outgoing = (sent ?? []).map(message => ({
    key: 'sent:' + message.id,
    yours: true,
    moves: true,
    node: (
      <YouCard
        text={message.text}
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
      <History activity={activity} answers={answers} agent={agent} openPicture={loadPicture ? setPicture : undefined} />
      <ThreadRows items={outgoing} followsHistory={hasHistory} />
      {picture?.picture && loadPicture && (
        <PicturePreview key={picture.picture} name={picture.name} id={picture.picture}
          loadPicture={loadPicture} close={() => setPicture(undefined)} />
      )}
    </>
  );
}

function PicturePreview({ name, id, loadPicture, close }: { name: string; id: string; loadPicture: LoadPicture; close(): void }) {
  const { colors, s } = useTheme();
  const [uri, setUri] = useState<string | null>();
  useEffect(() => {
    const reading = new AbortController();
    loadPicture(id, reading.signal).then(
      value => { if (!reading.signal.aborted) setUri(value); },
      () => { if (!reading.signal.aborted) setUri(null); },
    );
    return () => reading.abort();
  }, [id, loadPicture]);
  return (
    <Modal onRequestClose={close} testID="chat-picture">
      <View style={[styles.picturePage, { backgroundColor: colors.bg }]}>
        <View style={styles.pictureHeading}>
          <Text style={[s.text, s.grow]} numberOfLines={1}>{name}</Text>
          <Button title="Close" link onPress={close} />
        </View>
        {uri ? (
          <Image source={{ uri }} style={s.grow} resizeMode="contain" accessibilityLabel={name} onError={() => setUri(null)} />
        ) : uri === undefined ? (
          <ActivityIndicator accessibilityLabel="Loading picture" color={colors.accent} />
        ) : (
          <Text style={s.secondary} accessibilityLiveRegion="polite">Could not load this picture.</Text>
        )}
      </View>
    </Modal>
  );
}

function ThreadRows({
  items,
  hasActivity = false,
  followsHistory = false,
}: {
  items: ThreadItem[];
  hasActivity?: boolean;
  followsHistory?: boolean;
}) {
  const { s } = useTheme();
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
  return (
    <>
      {items.map((item, index) => {
        const turn = item.yours && (followsHistory || index > 0) && (
          <View style={[s.divider, styles.turn]} />
        );
        return settles(item) ? (
          <Appear key={item.key} rise={item.yours ? 14 : 6}>
            {turn}
            {item.node}
          </Appear>
        ) : (
          <React.Fragment key={item.key}>
            {turn}
            {item.node}
          </React.Fragment>
        );
      })}
    </>
  );
}

const styles = StyleSheet.create({
  prompt: {
    borderWidth: 1,
    borderRadius: 8,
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
  quoted: { paddingLeft: 9, borderLeftWidth: 2 },
  reply: { gap: 4, paddingTop: 10, paddingBottom: 5, paddingHorizontal: 2 },
  author: { flexDirection: 'row', alignItems: 'center', gap: 5 },
  work: { paddingTop: 10, paddingHorizontal: 2 },
  turn: { marginVertical: 12 },
  picturePage: { flex: 1, padding: 16, gap: 12 },
  pictureHeading: { flexDirection: 'row', alignItems: 'center', gap: 12 },
});
