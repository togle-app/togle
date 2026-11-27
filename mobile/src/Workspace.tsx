import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  ActivityIndicator,
  Animated,
  BackHandler,
  Easing,
  Keyboard,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native';
import { deviceStore, tokenFor, type Plan } from './account';
import { Agents } from './Agents';
import { EMPTY_DRAFT, type ChatDraft, type ChangeDraft } from './ChatDock';
import type { Answer } from './ChatThread';
import { config } from './config.generated';
import {
  createPhoneClient,
  type Device,
  type PhoneChatAction,
  type PhoneClient,
  type PhoneState,
  type Task,
} from './device-client';
import { Icon } from './icons';
import { arriving, leaving, motion, passing, useStill } from './motion';
import {
  keepReport,
  reportKey,
  type KeptReports,
  type LoadReport,
} from './ReportUsage';
import type { SentMessage } from './sent';
import { Session, type ChangeSent } from './Session';
import { Todo, type WaitingQuestion } from './Todo';
import {
  Block,
  Button,
  ErrorMessage,
  useGutter,
  useInsets,
  useTheme,
} from './ui';

type Tab = 'Agents' | 'To-do';
/** The account's place on the Togle Pro waitlist: unknown until the account service has answered. */
export type Waitlist = {
  joined?: boolean;
  busy: boolean;
  error: string;
  change(): void;
};
type PairingAction = 'scan' | 'paste' | 'code';
type Selection = { host: string; task: string; title: string; agent: string };
const sessionKey = (host: string, task: string) => JSON.stringify([host, task]);
const EMPTY_ANSWERS: Answer[] = [];
const EMPTY_SENT: SentMessage[] = [];

/**
 * What a computer no longer shares is not kept on the phone: a report goes when its computer stops sharing reports or
 * no longer lists the session, and all of a computer's reports go with the computer. An offline computer's stay.
 */
function prune(kept: KeptReports, devices: Device[]) {
  for (const key of [...kept.keys()]) {
    const [device, session] = JSON.parse(key) as [string, string];
    const host = devices.find(item => item.device === device);
    const shared =
      host &&
      (!host.online ||
        (host.phoneReports === true &&
          (!session || host.tasks.some(task => task.key === session))));
    if (!shared) kept.delete(key);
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
  waitlist,
  onAccount,
}: {
  userId: string;
  email: string;
  plan: Plan;
  waitlist?: Waitlist;
  onAccount?(): void;
}) {
  const { s, colors } = useTheme();
  const insets = useInsets();
  const [tab, setTab] = useState<Tab>('Agents');
  const [phone, setPhone] = useState<PhoneState>();
  const [linkError, setLinkError] = useState('');
  const [retry, setRetry] = useState(0);
  const [showingCode, setShowingCode] = useState(false);
  const [pairingAction, setPairingAction] = useState<PairingAction>();
  const [showPaste, setShowPaste] = useState(false);
  const [invitation, setInvitation] = useState('');
  const [selected, setSelected] = useState<Selection>();
  // The session that was just closed: it stays drawn while it moves off the screen.
  const [closing, setClosing] = useState<Selection>();
  const [answers, setAnswers] = useState<Record<string, Answer[]>>({});
  const [drafts, setDrafts] = useState<Record<string, ChatDraft>>({});
  const [sent, setSent] = useState<Record<string, SentMessage[]>>({});
  // Conversations and usage read before, so that a place opens filled and is read again behind what it shows.
  const kept = useRef<KeptReports>(new Map()).current;
  const inFlight = useRef(new Set<string>());
  const pairingClient = useRef<PhoneClient | null>(null);
  const client = useRef<PhoneClient | null>(null);
  const permitted = plan !== 'free';
  const connected =
    permitted &&
    phone?.standing === 'member' &&
    phone.link === 'member' &&
    phone.connection === 'on';
  const devices = permitted ? phone?.devices ?? [] : [];
  const waiting: WaitingQuestion[] = [];
  if (connected) {
    for (const host of devices) {
      if (!host.canAct) continue;
      for (const task of host.tasks) {
        const needsAnswer = questionIn(task);
        const previous = answers[sessionKey(host.device, task.key)];
        if (
          needsAnswer &&
          !previous?.some(
            answer =>
              answer.phase === 'sent' && answer.request === needsAnswer.id,
          )
        ) {
          waiting.push({ host, task, request: needsAnswer });
        }
      }
    }
  }

  const drawn = selected ?? closing;
  const host = drawn && devices.find(device => device.device === drawn.host);
  const task = host?.tasks.find(item => item.key === drawn?.task);
  const request = task && questionIn(task);
  const key = drawn && sessionKey(drawn.host, drawn.task);
  const sessionAnswers = (key && answers[key]) || EMPTY_ANSWERS;
  const activeSession = tab === 'Agents' && !!selected && !!host;
  const canReply = connected && !!host?.canAct;
  const loadReport = useCallback<LoadReport>(async (device, query) => {
    const current = client.current;
    if (!current) throw new Error('The device connection is closed.');
    return current.readReport(device, query);
  }, []);

  useEffect(() => {
    if (!permitted || !config.relay) return;
    setShowingCode(false);
    setPairingAction(undefined);
    setShowPaste(false);
    setInvitation('');
    let active = true;
    const phoneClient = createPhoneClient({
      relay: config.relay,
      name: Platform.OS === 'ios' ? 'iPhone' : 'Android phone',
      email,
      accessToken: () => tokenFor(userId),
      store: deviceStore(userId),
      onChange: state => {
        if (!active) return;
        setPhone(state);
        if (state.standing === 'member') prune(kept, state.devices);
        else kept.clear();
        if (state.standing === 'member') {
          setShowingCode(false);
          setInvitation('');
          setShowPaste(false);
        }
        if (state.standing === 'removed') {
          setSelected(undefined);
          setClosing(undefined);
          setAnswers({});
          setDrafts({});
          setSent({});
        }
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
    };
  }, [email, userId, permitted, retry, kept]);

  useEffect(() => {
    if (!activeSession) return;
    const listener = BackHandler.addEventListener('hardwareBackPress', () => {
      setClosing(selected);
      setSelected(undefined);
      return true;
    });
    return () => listener.remove();
  }, [activeSession, selected]);

  // Back to the list at the press; the page keeps its place on the screen for the moment it takes to move away.
  function closeSession() {
    setClosing(selected);
    setSelected(undefined);
  }

  function openSession(device: Device, next: Task) {
    Keyboard.dismiss();
    setClosing(undefined);
    setSelected({
      host: device.device,
      task: next.key,
      title: next.title,
      agent: next.agent,
    });
    setTab('Agents');
  }

  async function startPairing(action: PairingAction) {
    const current = client.current;
    if (!current || showingCode || phone?.invitation || pairingClient.current)
      return;
    pairingClient.current = current;
    setLinkError('');
    setPairingAction(action);
    try {
      if (action === 'code') {
        setInvitation('');
        setShowPaste(false);
        setShowingCode(true);
        await current.pair();
        return;
      }
      let value = invitation;
      setInvitation('');
      if (action === 'scan') {
        try {
          const { DataScanner } =
            require('react-native-data-scanner') as typeof import('react-native-data-scanner');
          const code = await DataScanner.scanBarcode({ targetFormats: ['qr'] });
          value = code.value;
        } catch (failure) {
          if (current !== client.current) return;
          if (
            failure instanceof Error &&
            failure.message.includes('Barcode scan was canceled.')
          )
            return;
          setLinkError(
            'Could not scan with the camera. Paste an invitation or show a pairing code instead.',
          );
          return;
        }
      }
      if (current !== client.current) return;
      Keyboard.dismiss();
      await current.joinInvitation(value);
      if (current === client.current) setShowPaste(false);
    } catch (failure) {
      if (current !== client.current) return;
      setShowingCode(false);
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
      if (current === client.current)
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
    inFlight.current.add(key);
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
      inFlight.current.delete(key);
    }
  }

  const changeDraft: ChangeDraft = update => {
    if (!key) return;
    setDrafts(values => ({
      ...values,
      [key]: update(values[key] ?? EMPTY_DRAFT),
    }));
  };

  const changeSent: ChangeSent = update => {
    if (!key) return;
    setSent(values => ({
      ...values,
      [key]: update(values[key] ?? EMPTY_SENT),
    }));
  };

  // A finger on a session, or a question waiting in To-do: its conversation is asked for now, so it is there when
  // the page opens. One kept already is read again by the page itself.
  const peek = useCallback(
    (device: Device, next: Task) => {
      if (!device.online || device.phoneReports !== true) return;
      const place = reportKey(device.device, next.key);
      if (kept.has(place)) return;
      loadReport(device.device, {
        kind: 'session',
        task: next.key,
        view: 'chat',
      }).then(
        report => keepReport(kept, place, report),
        () => {},
      );
    },
    [kept, loadReport],
  );
  const toAnswer = waiting
    .slice(0, 3)
    .map(item => sessionKey(item.host.device, item.task.key))
    .join('\n');
  useEffect(() => {
    for (const item of waiting.slice(0, 3)) peek(item.host, item.task);
    // The list is rebuilt on every draw: its first three sessions, by name, say when it changed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [toAnswer, peek]);

  async function chat(action: PhoneChatAction) {
    const current = client.current;
    if (!current || !selected || !canReply || task?.canSend !== true)
      throw new Error('Continue this conversation on its computer.');
    return current.chat(selected.host, selected.task, action);
  }

  const reconnect = () => {
    setPhone(undefined);
    setLinkError('');
    setShowingCode(false);
    setPairingAction(undefined);
    setInvitation('');
    setShowPaste(false);
    setRetry(value => value + 1);
  };
  const notice = !permitted ? (
    <Block style={styles.gate}>
      <Icon name="agents" color={colors.ink} size={19} />
      <Text accessibilityRole="header" style={[s.h2, styles.centered]}>
        See your agents with Togle Pro
      </Text>
      <Text style={[s.secondary, styles.centered]}>
        {waitlist?.joined
          ? 'You’re on the Pro waitlist.'
          : 'Pro brings the agents on your computers and servers to your phone.'}
      </Text>
      <ErrorMessage message={waitlist?.error ?? ''} />
      {waitlist && (waitlist.joined !== undefined || !!waitlist.error) && (
        <Button
          title={
            waitlist.joined === undefined
              ? 'Try again'
              : waitlist.joined
              ? 'Leave waitlist'
              : 'Join waitlist'
          }
          primary={waitlist.joined === false}
          disabled={waitlist.busy}
          onPress={waitlist.change}
        />
      )}
      {onAccount && <Button title="View account" link onPress={onAccount} />}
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
  ) : phone?.standing !== 'member' ? (
    <Block>
      <Text style={s.h2}>
        {phone?.standing === 'removed'
          ? 'Add this phone again'
          : 'Connect this phone'}
      </Text>
      <Text style={s.secondary}>
        On your managing computer, open Togle → Settings → Devices → Add a
        device.
      </Text>
      {phone?.invitation === 'waiting' && (
        <Text style={s.text} accessibilityLiveRegion="polite">
          Approve this phone on your computer.
        </Text>
      )}
      {phone?.code && (
        <>
          <Text
            selectable
            accessibilityLabel={'Pairing code ' + phone.code.code}
            testID="pairing-code"
            style={[s.h1, styles.code, { backgroundColor: colors.tint }]}
          >
            {phone.code.code}
          </Text>
          <Text style={s.text}>
            {phone.code.joined
              ? 'Approve this phone on your computer.'
              : 'Enter this code on your computer.'}
          </Text>
        </>
      )}
      <ErrorMessage
        message={linkError || phone?.code?.problem || phone?.problem || ''}
      />
      {phone?.link === 'refused' || !phone ? (
        <Button title="Try again" onPress={reconnect} />
      ) : showingCode || phone.invitation ? (
        <Button
          title="Cancel pairing"
          disabled={phone.link === 'member'}
          onPress={() => {
            client.current?.cancelPair();
            setShowingCode(false);
            setLinkError('');
          }}
        />
      ) : phone.link === 'member' ? (
        <Button title="Try again" onPress={reconnect} />
      ) : (
        <>
          <Button
            title={
              pairingAction === 'scan' ? 'Opening scanner…' : 'Scan QR code'
            }
            primary
            disabled={!!pairingAction}
            onPress={() => startPairing('scan')}
          />
          {showPaste ? (
            <>
              <TextInput
                accessibilityLabel="Pairing invitation"
                style={s.field}
                value={invitation}
                onChangeText={setInvitation}
                autoCapitalize="none"
                autoCorrect={false}
                autoComplete="off"
                returnKeyType="go"
                maxLength={120}
                secureTextEntry
                onSubmitEditing={() => {
                  if (invitation.trim()) startPairing('paste');
                }}
              />
              <Button
                title="Use invitation"
                onPress={() => startPairing('paste')}
                disabled={!invitation.trim() || !!pairingAction}
              />
            </>
          ) : (
            <Button
              title="Paste invitation"
              disabled={!!pairingAction}
              onPress={() => setShowPaste(true)}
            />
          )}
          <Button
            title="Show pairing code"
            link
            disabled={!!pairingAction}
            onPress={() => startPairing('code')}
          />
        </>
      )}
    </Block>
  ) : !connected ? (
    <Block>
      <Text style={s.text}>
        {phone.connection === 'off'
          ? 'Device connection is switched off for this account.'
          : phone.connection === 'needs-pro'
          ? 'Device connection requires Togle Pro.'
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

  return (
    <View style={s.fill}>
      <View style={s.grow}>
        <Pane
          active={tab === 'Agents' && !activeSession}
          shift={activeSession ? -PAGE_SHIFT : 0}
        >
          <Agents
            devices={devices}
            active={tab === 'Agents' && !activeSession}
            loadReport={loadReport}
            notice={notice}
            hint={permitted ? 'Your computers and servers' : undefined}
            kept={kept}
            onPeek={peek}
            onOpen={openSession}
          />
        </Pane>
        <Pane active={tab === 'To-do'} narrow>
          <Todo userId={userId} waiting={waiting} onOpen={openSession} />
        </Pane>
        {drawn && host && (
          <Pane
            key={key}
            active={activeSession}
            detail
            shift={tab === 'Agents' ? PAGE_SHIFT : 0}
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
              onBack={closeSession}
              onReply={reply}
              draft={(key && drafts[key]) || EMPTY_DRAFT}
              changeDraft={changeDraft}
              sent={(key && sent[key]) || EMPTY_SENT}
              changeSent={changeSent}
              kept={kept}
              onChat={chat}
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
          {(['To-do', 'Agents'] as const).map(name => (
            <Pressable
              key={name}
              accessibilityRole="tab"
              accessibilityLabel={name}
              accessibilityState={{ selected: tab === name }}
              android_ripple={{
                color: colors.line,
                borderless: true,
                radius: 44,
              }}
              style={styles.tab}
              onPress={() => {
                Keyboard.dismiss();
                if (name === 'Agents' && tab === name) closeSession();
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
                <Icon
                  name={name === 'To-do' ? 'todo' : 'agents'}
                  color={tab === name ? colors.accent : colors.muted}
                  size={19}
                />
              </View>
              <Text
                style={[
                  s.tiny,
                  { color: tab === name ? colors.accent : colors.muted },
                ]}
              >
                {name}
              </Text>
            </Pressable>
          ))}
        </View>
      </View>
    </View>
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
  narrow,
  shift = 0,
  onGone,
  children,
}: {
  active: boolean;
  detail?: boolean;
  /** A single list reads best as a column; the Agents page takes the width for two columns of computers. */
  narrow?: boolean;
  /** Where it is while put away, to the right (more than 0) or to the left of its place. */
  shift?: number;
  /** Put away and off the screen: a page that was closed can be dropped now. */
  onGone?(): void;
  children: React.ReactNode;
}) {
  const { s } = useTheme();
  const gutter = useGutter();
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
      {detail ? (
        children
      ) : (
        <ScrollView
          style={s.fill}
          contentContainerStyle={[
            s.page,
            styles.page,
            { paddingHorizontal: gutter },
            narrow ? { maxWidth: 660 + 2 * gutter } : styles.wide,
          ]}
          keyboardShouldPersistTaps="handled"
        >
          {children}
        </ScrollView>
      )}
    </Animated.View>
  );
}

const styles = StyleSheet.create({
  page: { alignSelf: 'center', width: '100%' },
  wide: { maxWidth: 1040 },
  gate: {
    alignItems: 'center',
    paddingVertical: 26,
    paddingHorizontal: 20,
    gap: 10,
  },
  centered: { textAlign: 'center' },
  code: {
    alignSelf: 'flex-start',
    fontSize: 25,
    letterSpacing: 2,
    borderRadius: 8,
    padding: 12,
  },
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
  tabIcon: {
    width: 49,
    height: 28,
    alignItems: 'center',
    justifyContent: 'center',
  },
  tabHighlight: { borderRadius: 17 },
});
