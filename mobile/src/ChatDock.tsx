import React, { useEffect, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native';
import { DeliveryTicks, Icon } from './icons';
import type { QueuedRemoteReply } from './device-client';
import { Pop } from './motion';
import type { PhoneQueue } from './phone-report';
import { Button, ErrorMessage, useTheme } from './ui';

export type ChatDraft = { text: string; quote?: string };
export type ChangeDraft = (update: (draft: ChatDraft) => ChatDraft) => void;
export const EMPTY_DRAFT: ChatDraft = { text: '' };
export const MESSAGE_LIMIT = 4_000;

/** The message box under a conversation: Stop while nothing is written, the send arrow once something is. */
export function ChatDock({
  agent,
  review,
  draft,
  waiting,
  stop,
  stopping,
  status,
  error,
  side = 14,
  onChange,
  onRemoveQuote,
  onSend,
}: {
  agent: string;
  review?: boolean;
  draft: ChatDraft;
  waiting: boolean;
  stop?: () => void;
  /** Stop was pressed and the computer has not said yet that the task stopped. */
  stopping?: boolean;
  status: string;
  error: string;
  side?: number;
  onChange(value: string): void;
  onRemoveQuote(): void;
  onSend(): void;
}) {
  const { s, colors, isDark } = useTheme();
  const input = useRef<React.ComponentRef<typeof TextInput>>(null);
  const lastQuote = useRef(draft.quote);
  useEffect(() => {
    if (draft.quote && draft.quote !== lastQuote.current) input.current?.focus();
    lastQuote.current = draft.quote;
  }, [draft.quote]);
  const length = draft.text.trim().length;
  const written = length > 0;
  const over = length > MESSAGE_LIMIT;
  const disabled = !written || over;
  return (
    <View style={[s.divider, { backgroundColor: colors.surface }]}>
      <View style={[styles.dock, { paddingHorizontal: side }]}>
        {!!draft.quote && (
          <View style={[styles.quote, { borderLeftColor: colors.accent, backgroundColor: colors.tint }]}>
            <Text style={[s.secondary, s.grow]} numberOfLines={2}>{draft.quote}</Text>
            <Pressable accessibilityLabel="Remove quote" accessibilityRole="button"
              onPress={onRemoveQuote} style={styles.removeQuote}>
              <Text style={[styles.close, { color: colors.muted }]}>×</Text>
            </Pressable>
          </View>
        )}
        <View
          style={[
            styles.box,
            styles.composer,
            review && styles.rounded,
            { backgroundColor: colors.bg, borderColor: colors.line },
          ]}
        >
          <TextInput
            ref={input}
            accessibilityLabel={
              waiting ? `Queue a message for ${agent}` : `Message ${agent}`
            }
            testID="chat-message"
            placeholder={waiting ? 'Queue a message' : review ? 'Reply to task' : `Message ${agent}`}
            placeholderTextColor={colors.muted}
            value={draft.text}
            onChangeText={onChange}
            multiline
            style={[s.field, styles.input]}
          />
          {/* Stop gives its place to the send arrow with the first letter written, and takes it back. */}
          <Pop
            mark={stop && !written ? 'stop' : 'send'}
            style={styles.roundFrame}
          >
            {stop && !written ? (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Stop task"
                accessibilityState={{ disabled: !!stopping, busy: !!stopping }}
                disabled={stopping}
                hitSlop={4}
                onPress={stop}
                android_ripple={{ color: colors.line }}
                style={[styles.round, { backgroundColor: colors.dangerSoft }]}
              >
                {stopping ? (
                  <ActivityIndicator size="small" color={colors.danger} />
                ) : (
                  <View
                    style={[styles.square, { backgroundColor: colors.danger }]}
                  />
                )}
              </Pressable>
            ) : (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={waiting ? 'Queue message' : 'Send message'}
                accessibilityState={{ disabled }}
                testID="chat-send"
                disabled={disabled}
                hitSlop={4}
                onPress={onSend}
                android_ripple={{
                  color: isDark ? 'rgba(0,0,0,.2)' : 'rgba(255,255,255,.24)',
                }}
                style={[
                  styles.round,
                  { backgroundColor: colors.ink },
                  disabled && styles.off,
                ]}
              >
                <Icon name={review ? "arrowUp" : "send"} color={colors.bg} size={19} />
              </Pressable>
            )}
          </Pop>
        </View>
        {over && (
          <Text accessibilityLiveRegion="polite" style={s.error}>
            {`Shorten your message to ${MESSAGE_LIMIT.toLocaleString()} characters to send.`}
          </Text>
        )}
        {!!status && (
          <Text accessibilityLiveRegion="polite" style={s.secondary}>
            {status}
          </Text>
        )}
        <ErrorMessage message={error} />
      </View>
    </View>
  );
}

/** In the message box's place when this phone cannot write to the session: why, and where it can be done. */
export function ReplyNotice({
  icon,
  title,
  detail,
  children,
  side = 14,
}: {
  icon: 'laptop' | 'server' | 'lock';
  title: string;
  detail?: string;
  children?: React.ReactNode;
  side?: number;
}) {
  const { s, colors } = useTheme();
  return (
    <View style={[s.divider, { backgroundColor: colors.surface }]}>
      <View style={[styles.dock, { paddingHorizontal: side }]}>
        <View
          testID="reply-notice"
          style={[
            styles.box,
            styles.notice,
            { backgroundColor: colors.bg, borderColor: colors.line },
          ]}
        >
          <Icon name={icon} color={colors.muted} size={19} />
          <View style={s.grow}>
            <Text style={s.label}>{title}</Text>
            {!!detail && <Text style={s.meta}>{detail}</Text>}
            {children}
          </View>
        </View>
      </View>
    </View>
  );
}

/**
 * The messages the agent holds until it can take them. `gone` are places in the list that were taken out here a moment
 * ago: they leave the screen at the press, before the computer has said so.
 */
export function ChatQueue({
  queue,
  host,
  busy,
  gone,
  onSend,
  onRemove,
}: {
  queue: PhoneQueue;
  host: string;
  busy?: 'send' | 'remove';
  gone?: number[];
  onSend?: () => void;
  onRemove?: (index: number) => void;
}) {
  const { s, colors } = useTheme();
  const shown = queue.messages
    .map((text, index) => ({ text, index }))
    .filter(({ index }) => !gone?.includes(index));
  if (!shown.length) return null;
  return (
    <View style={[styles.queue, { borderColor: colors.line }]}>
      <Text accessibilityRole="header" style={[s.h2, styles.queueTitle]}>
        Queued on {host}
      </Text>
      {shown.map(({ text, index }) => (
        <View key={index} style={[s.topRow, s.divider, styles.queueItem]}>
          <Text selectable style={[s.message, s.grow]}>
            {text}
          </Text>
          <DeliveryTicks state="sent" />
          {onRemove && (
            <Button
              title="Remove"
              accessibilityLabel={`Remove queued message ${index + 1}`}
              link
              disabled={!!busy}
              onPress={() => onRemove(index)}
            />
          )}
        </View>
      ))}
      {!!queue.note && <Text style={s.secondary}>{queue.note}</Text>}
      {queue.canSend && onSend && (
        <Button
          title={busy === 'send' ? 'Sending…' : 'Send now'}
          onPress={onSend}
          disabled={!!busy}
        />
      )}
    </View>
  );
}

export function QueuedReplies({ replies, deviceName, onRemove }: {
  replies: QueuedRemoteReply[];
  deviceName(device: string): string | undefined;
  onRemove(reply: QueuedRemoteReply): Promise<void>;
}) {
  const { s, colors } = useTheme();
  const [problem, setProblem] = useState('');
  if (!replies.length) return null;
  return (
    <View style={[styles.queue, { borderColor: colors.line }]}>
      <Text accessibilityRole="header" style={[s.h2, styles.queueTitle]}>Queued on this phone</Text>
      {replies.map((reply, index) => (
        <View key={reply.id} style={[s.topRow, s.divider, styles.queueItem]}>
          <View style={s.grow}>
            {!!reply.quote && <Text style={s.secondary} numberOfLines={2}>“{reply.quote}”</Text>}
            <Text selectable style={s.message}>{reply.text}</Text>
            <Text style={s.secondary}>
              {reply.state === 'failed' ? reply.error || 'Delivery unconfirmed.'
                : reply.state === 'sending' ? 'Sending…'
                : `Waiting for ${deviceName(reply.device) ?? 'the device'}`}
            </Text>
          </View>
          <Button
            title="Remove"
            accessibilityLabel={`Remove queued reply ${index + 1}`}
            link
            disabled={reply.state === 'sending'}
            onPress={() => {
              setProblem('');
              onRemove(reply).catch(error => setProblem(error instanceof Error ? error.message : 'Could not remove the queued reply.'));
            }}
          />
        </View>
      ))}
      <ErrorMessage message={problem} />
    </View>
  );
}

const styles = StyleSheet.create({
  dock: { paddingVertical: 9, gap: 6 },
  quote: { flexDirection: 'row', alignItems: 'center', borderLeftWidth: 3, borderRadius: 6, paddingLeft: 10 },
  removeQuote: { minHeight: 44, minWidth: 44, justifyContent: 'center', alignItems: 'center' },
  close: { fontSize: 22 },
  box: {
    minHeight: 56,
    flexDirection: 'row',
    borderWidth: 1,
    borderRadius: 10,
  },
  rounded: { borderRadius: 24 },
  composer: {
    alignItems: 'flex-end',
    gap: 6,
    paddingVertical: 5,
    paddingLeft: 12,
    paddingRight: 5,
  },
  input: {
    flex: 1,
    minWidth: 0,
    minHeight: 44,
    maxHeight: 100,
    borderWidth: 0,
    backgroundColor: 'transparent',
    paddingHorizontal: 2,
    paddingVertical: 10,
  },
  round: {
    width: 44,
    height: 44,
    alignItems: 'center',
    justifyContent: 'center',
    borderRadius: 22,
  },
  // Android draws a touch ripple as a rectangle: the frame around the button cuts it to the circle.
  roundFrame: { borderRadius: 22, overflow: 'hidden' },
  off: { opacity: 0.5 },
  square: { width: 10, height: 10, borderRadius: 1 },
  notice: {
    alignItems: 'center',
    gap: 14,
    paddingVertical: 7,
    paddingHorizontal: 15,
  },
  queue: {
    marginTop: 10,
    padding: 10,
    gap: 8,
    borderWidth: 1,
    borderRadius: 8,
  },
  queueTitle: { fontSize: 16, letterSpacing: -0.4 },
  queueItem: { paddingTop: 4 },
});
