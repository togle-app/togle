import React, { useMemo, useRef, useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import type { RemoteRequest } from '../../src/shared/reach';
import {
  approvalTitle,
  canReviewApproval,
  type ApprovalChoice,
} from '../../src/shared/remote-approval';
import type { Device, PhoneChatAction, Task } from './device-client';
import { Icon } from './icons';
import { Button, ErrorMessage, useTheme, wordsOf } from './ui';

type Decision = {
  token: string;
  choice: ApprovalChoice;
  state: 'sending' | 'confirmed' | 'failed';
  error?: string;
};

/**
 * The action an agent waits with, when this phone may decide about it. `send` takes the decision to the computer. It is
 * missing where the phone may not decide.
 */
export function useApproval(
  host: Device,
  task: Task | undefined,
  send: ((action: PhoneChatAction) => Promise<unknown>) | undefined,
) {
  const inFlight = useRef(false);
  const [last, setLast] = useState<Decision>();
  const waiting =
    send && host.online && !host.tasksPending && task?.mine && task.state === 'waiting'
      ? task.pending
      : undefined;
  const review = useMemo(() => waiting?.find(canReviewApproval), [waiting]);
  const decision = review?.approval === last?.token ? last : undefined;
  const request = decision?.state === 'confirmed' ? undefined : review;

  function decide(choice: ApprovalChoice) {
    const token = request?.approval;
    if (!send || !token || inFlight.current) return;
    inFlight.current = true;
    setLast({ token, choice, state: 'sending' });
    send({ what: choice, token, request: request.id })
      .then(
        () => setLast({ token, choice, state: 'confirmed' }),
        failure =>
          setLast({
            token,
            choice,
            state: 'failed',
            error: wordsOf(failure, 'The host did not confirm the decision.'),
          }),
      )
      .finally(() => {
        inFlight.current = false;
      });
  }

  return {
    /** What the agent waits with, also right after the decision. */
    review,
    /** The same while it still needs a decision. */
    request,
    decision,
    busy: last?.state === 'sending',
    decide,
  };
}

/** What the agent wants to do, in full, with the two answers. The page around it draws the frame. */
export function ApprovalCard({
  host,
  request,
  decision,
  busy,
  onDecide,
}: {
  host: Pick<Device, 'name' | 'role'>;
  request: RemoteRequest;
  decision?: Pick<Decision, 'choice' | 'state' | 'error'>;
  busy?: boolean;
  onDecide(choice: ApprovalChoice): void;
}) {
  const { s, colors } = useTheme();
  const sending = decision?.state === 'sending' ? decision.choice : undefined;
  return (
    <>
      <View style={styles.host}>
        <Icon
          name={host.role === 'server' ? 'server' : 'laptop'}
          size={15}
          color={colors.muted}
        />
        <Text style={[s.small, styles.hostName]}>{`On ${host.name}`}</Text>
      </View>
      <Text accessibilityRole="header" style={[s.h2, styles.title]}>
        {approvalTitle(request)}
      </Text>
      {request.folder ? (
        <Text selectable style={s.secondary}>
          {request.folder}
        </Text>
      ) : null}
      <Text
        selectable
        style={[
          s.message,
          s.mono,
          styles.action,
          { backgroundColor: colors.raised },
        ]}
      >
        {request.command ?? request.files?.join('\n')}
      </Text>
      {request.danger ? (
        <Text style={[s.secondary, { color: colors.danger }]}>
          {request.danger}
        </Text>
      ) : null}
      <View style={styles.choices}>
        <Button
          title={sending === 'allow-once' ? 'Allowing…' : 'Allow once'}
          primary
          disabled={busy}
          onPress={() => onDecide('allow-once')}
        />
        <Button
          title={sending === 'refuse-approval' ? 'Refusing…' : 'Refuse'}
          danger
          disabled={busy}
          onPress={() => onDecide('refuse-approval')}
        />
      </View>
      <ErrorMessage message={decision?.error ?? ''} />
    </>
  );
}

const styles = StyleSheet.create({
  host: { flexDirection: 'row', gap: 6, alignItems: 'center' },
  hostName: { flexShrink: 1 },
  title: { fontSize: 16, letterSpacing: -0.4 },
  action: { padding: 10, borderRadius: 7 },
  choices: { flexDirection: 'row', flexWrap: 'wrap', gap: 8 },
});
