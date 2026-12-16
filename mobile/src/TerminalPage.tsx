import React, { useEffect, useRef, useState } from 'react';
import {
  Alert,
  BackHandler,
  Keyboard,
  Pressable,
  ScrollView,
  StatusBar,
  StyleSheet,
  Text,
  useWindowDimensions,
  View,
} from 'react-native';
import { AgentMark, Icon } from './icons';
import { Appear, Spin } from './motion';
import {
  TerminalView,
  type HeldKey,
  type TerminalHandle,
  type TerminalKey,
} from './TerminalView';
import {
  Button,
  Palette,
  Rounded,
  Sheet,
  useInsets,
  useKeyboardSpace,
  useTheme,
} from './ui';

export type TerminalTab = {
  id: string;
  /** Its word in the pill. An agent shows its mark instead. */
  label: string;
  agent?: string;
  title: string;
  state: 'working' | 'waiting' | 'idle' | 'failed';
  note: string;
};

/** The screen behind one tab: the computer's terminal, or a recorded one. */
export type TerminalFeed = {
  /** Another key is another screen, which the view starts afresh. */
  key: string;
  cols: number;
  rows?: number;
  /** Hands over what the terminal shows now, then each change. */
  watch(write: (text: string) => void): () => void;
  input(text: string): void;
};

export type TerminalApproval = {
  host: string;
  folder: string;
  title: string;
  command: string;
};

// The colours of the desktop's terminal in its dark theme.
const SCREEN = {
  background: '#0f1217',
  foreground: '#e6e8ee',
  cursor: '#e6e8ee',
  selection: '#3b4a6b',
};

// The first ones show without a scroll: an agent's menus take the arrows, and its modes Shift+Tab.
const KEYS: {
  name: string;
  label: string;
  key?: TerminalKey | string;
  held?: HeldKey[];
  text?: string;
  hold?: HeldKey;
}[] = [
  { name: 'Escape', label: 'Esc', key: 'escape' },
  { name: 'Tab', label: 'Tab', key: 'tab' },
  { name: 'Shift Tab', label: '⇧Tab', key: 'tab', held: ['shift'] },
  { name: 'Up', label: '↑', key: 'up' },
  { name: 'Down', label: '↓', key: 'down' },
  { name: 'Control', label: 'Ctrl', hold: 'ctrl' },
  { name: 'Control C', label: '^C', key: 'c', held: ['ctrl'] },
  { name: 'Alt', label: 'Alt', hold: 'alt' },
  { name: 'Left', label: '←', key: 'left' },
  { name: 'Right', label: '→', key: 'right' },
  ...['|', '/', '-', '~', '_', '`', "'", '"'].map(text => ({
    name: text,
    label: text,
    text,
  })),
];

const ARROWS = ['←', '↑', '↓', '→'];

// A terminal of few columns stays in the middle of a wide screen. Its text does not grow without end.
const WIDEST_CELL = 11;

/**
 * A terminal over the whole screen, dark whatever the phone's theme. The pill at the bottom moves between the agent's
 * terminals, with its Chat first. The page opens watching: keys go to the terminal only after Type.
 */
export function TerminalPage(props: {
  tabs: TerminalTab[];
  open: string;
  feed?: TerminalFeed;
  approval?: TerminalApproval;
  onDecide(choice: 'allow' | 'refuse'): void;
  onOpen(id: string): void;
  onAdd(): void;
  onChat(): void;
  onClose(): void;
  onTextSize(step: 1 | -1): void;
  /** What else the menu offers for the terminal that is open. */
  actions?: { title: string; run(): void }[];
  /** Starts with the keyboard up: a terminal that was opened to type in. */
  typeAtOnce?: boolean;
}) {
  return (
    <Palette always="dark">
      <Page {...props} />
    </Palette>
  );
}

function Page({
  tabs,
  open,
  feed,
  approval,
  onDecide,
  onOpen,
  onAdd,
  onChat,
  onClose,
  onTextSize,
  actions = [],
  typeAtOnce = false,
}: React.ComponentProps<typeof TerminalPage>) {
  const { s, colors } = useTheme();
  const insets = useInsets();
  const keyboard = useKeyboardSpace();
  const terminal = useRef<TerminalHandle>(null);
  const pill = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const [typing, setTyping] = useState(false);
  const [held, setHeld] = useState<HeldKey[]>([]);
  const [menu, setMenu] = useState(false);
  const tab = tabs.find(item => item.id === open) ?? tabs[0];
  const { width, height } = useWindowDimensions();
  // Sideways there is room beside the terminal for the card, and none under it.
  const sideways = width > height;

  // The question about a paste takes the keyboard away for a moment. Typing goes on after it.
  const asking = useRef(false);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      close.current();
      return true;
    });
    // Putting the keyboard away ends typing.
    const away = Keyboard.addListener('keyboardDidHide', () => {
      if (!asking.current) setTyping(false);
    });
    return () => {
      back.remove();
      away.remove();
    };
  }, []);
  useEffect(() => setTyping(typeAtOnce), [open, typeAtOnce]);
  useEffect(() => {
    if (!typing) setHeld([]);
  }, [typing]);

  function askToPaste() {
    const answer = (paste: boolean) => () => {
      asking.current = false;
      if (paste) terminal.current?.paste(true);
    };
    asking.current = true;
    Alert.alert(
      'Paste several lines?',
      'The terminal may run each line as a command.',
      [
        { text: 'Cancel', style: 'cancel', onPress: answer(false) },
        { text: 'Paste', onPress: answer(true) },
      ],
      { userInterfaceStyle: 'dark' },
    );
  }
  const choose = (run: () => void) => () => {
    setMenu(false);
    run();
  };
  return (
    <View
      ref={keyboard.ref}
      onLayout={keyboard.onLayout}
      style={[
        StyleSheet.absoluteFill,
        styles.page,
        {
          paddingTop: insets.top,
          paddingBottom: keyboard.space || insets.bottom,
          paddingLeft: insets.left,
          paddingRight: insets.right,
        },
      ]}
    >
      <StatusBar barStyle="light-content" />
      <View style={styles.header}>
        <Corner icon="left" label="Close the terminal" onPress={onClose} />
        {tab.agent ? <AgentMark agent={tab.agent} size={30} /> : null}
        <View style={s.grow}>
          <Text accessibilityRole="header" numberOfLines={1} style={s.title}>
            {tab.title}
          </Text>
          <View style={styles.note}>
            <StateMark state={tab.state} />
            <Text
              accessibilityLiveRegion="polite"
              numberOfLines={1}
              style={[s.meta, styles.noteText]}
            >
              {tab.note}
            </Text>
          </View>
        </View>
        <Corner
          icon="more"
          label="Terminal options"
          onPress={() => setMenu(true)}
        />
      </View>
      <View style={[styles.body, sideways && styles.row]}>
        <View
          style={[styles.screen, feed && { maxWidth: feed.cols * WIDEST_CELL }]}
        >
          {feed ? (
            <Screen
              key={feed.key}
              feed={feed}
              name={tab.title}
              terminal={terminal}
              typing={typing}
              held={held}
              onHeldUsed={() => setHeld([])}
              onUnsafePaste={askToPaste}
              onTextSize={onTextSize}
            />
          ) : null}
        </View>
        {approval && !typing ? (
          <Appear
            rise={24}
            testID="terminal-approval"
            style={[styles.cardFrame, sideways && styles.cardBeside]}
          >
            <View
              style={[
                styles.card,
                { backgroundColor: colors.surface, borderColor: colors.line },
              ]}
            >
              <View style={styles.cardHost}>
                <Icon name="laptop" size={15} color={colors.muted} />
                <Text numberOfLines={1} style={[s.small, s.grow]}>
                  {`On ${approval.host} · ${approval.folder}`}
                </Text>
              </View>
              <Text accessibilityRole="header" style={[s.h2, styles.cardTitle]}>
                {approval.title}
              </Text>
              <Text
                selectable
                style={[
                  s.message,
                  s.mono,
                  styles.command,
                  { backgroundColor: colors.raised },
                ]}
              >
                {approval.command}
              </Text>
              <View style={styles.choices}>
                <Button
                  title="Allow once"
                  primary
                  onPress={() => onDecide('allow')}
                />
                <Button
                  title="Refuse"
                  danger
                  onPress={() => onDecide('refuse')}
                />
              </View>
            </View>
          </Appear>
        ) : null}
      </View>
      {typing ? (
        <KeyRow
          held={held}
          onHold={key =>
            setHeld(keys =>
              keys.includes(key)
                ? keys.filter(item => item !== key)
                : [...keys, key],
            )
          }
          onKey={(key, withKeys) => terminal.current?.press(key, withKeys)}
          onText={text => terminal.current?.type(text)}
          onPaste={() => terminal.current?.paste(false)}
          onDone={() => setTyping(false)}
        />
      ) : (
        <View style={styles.bar}>
          <View
            style={[
              styles.pill,
              { backgroundColor: colors.raised, borderColor: colors.line },
            ]}
          >
            <ScrollView
              ref={pill}
              horizontal
              showsHorizontalScrollIndicator={false}
              accessibilityRole="tablist"
              contentContainerStyle={styles.pillTabs}
              // A terminal that was just opened is the last one.
              onContentSizeChange={() => {
                if (tab.id === tabs[tabs.length - 1].id)
                  pill.current?.scrollToEnd({ animated: false });
              }}
            >
              <PillTab label="Chat" onPress={onChat}>
                <Icon name="geniChat" size={19} color={colors.muted} />
              </PillTab>
              {tabs.map(item => (
                <PillTab
                  key={item.id}
                  label={item.agent ? item.title : item.label}
                  selected={item.id === tab.id}
                  state={item.id === tab.id ? undefined : item.state}
                  onPress={() => onOpen(item.id)}
                >
                  {item.agent ? (
                    <AgentMark agent={item.agent} size={22} bare />
                  ) : (
                    <Text
                      maxFontSizeMultiplier={1.3}
                      style={[
                        s.mono,
                        {
                          color:
                            item.id === tab.id ? colors.accent : colors.ink,
                        },
                      ]}
                    >
                      {item.label}
                    </Text>
                  )}
                </PillTab>
              ))}
            </ScrollView>
          </View>
          <Round label="New terminal" onPress={onAdd}>
            <Icon name="plus" size={19} color={colors.ink} />
          </Round>
          <Round label="Type in the terminal" onPress={() => setTyping(true)}>
            <Text maxFontSizeMultiplier={1.3} style={s.label}>
              Type
            </Text>
          </Round>
        </View>
      )}
      <Sheet open={menu} onClose={() => setMenu(false)}>
        <Text accessibilityRole="header" style={s.h2}>
          {tab.title}
        </Text>
        <Button title="Larger text" onPress={() => onTextSize(1)} />
        <Button title="Smaller text" onPress={() => onTextSize(-1)} />
        {actions.map(action => (
          <Button
            key={action.title}
            title={action.title}
            onPress={choose(action.run)}
          />
        ))}
        <Button title="Close" link onPress={() => setMenu(false)} />
      </Sheet>
    </View>
  );
}

/** The terminal of one feed. It asks for the output once it is laid out, and lets go of the feed when it leaves. */
function Screen({
  feed,
  name,
  terminal,
  typing,
  held,
  onHeldUsed,
  onUnsafePaste,
  onTextSize,
}: {
  feed: TerminalFeed;
  name: string;
  terminal: React.RefObject<TerminalHandle | null>;
  typing: boolean;
  held: HeldKey[];
  onHeldUsed(): void;
  onUnsafePaste(): void;
  onTextSize(step: 1 | -1): void;
}) {
  const leave = useRef<() => void>(undefined);
  useEffect(() => () => leave.current?.(), []);
  return (
    <TerminalView
      ref={terminal}
      accessibilityLabel={name}
      style={styles.terminal}
      cols={feed.cols}
      rows={feed.rows}
      typing={typing}
      modifiers={held}
      theme={SCREEN}
      onGrid={() => {
        leave.current ??= feed.watch(text => {
          terminal.current?.write(text).catch(() => {});
        });
      }}
      onInput={({ nativeEvent }) => feed.input(nativeEvent.text)}
      onModifiersUsed={onHeldUsed}
      onUnsafePaste={onUnsafePaste}
      onTextSize={({ nativeEvent }) =>
        onTextSize(nativeEvent.step > 0 ? 1 : -1)
      }
    />
  );
}

/** Keys a phone's keyboard lacks, over the keyboard. Ctrl and Alt stay down until the next key. */
function KeyRow({
  held,
  onHold,
  onKey,
  onText,
  onPaste,
  onDone,
}: {
  held: HeldKey[];
  onHold(key: HeldKey): void;
  onKey(key: TerminalKey | string, held: HeldKey[]): void;
  onText(text: string): void;
  onPaste(): void;
  onDone(): void;
}) {
  const { s, colors } = useTheme();
  const key = (
    name: string,
    label: string,
    press: () => void,
    down?: boolean,
  ) => (
    <Rounded key={name} radius={8}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={name}
        accessibilityState={down === undefined ? undefined : { selected: down }}
        android_ripple={{ color: colors.line }}
        onPress={press}
        style={[
          styles.key,
          { backgroundColor: down ? colors.accent : colors.raised },
        ]}
      >
        <Text
          maxFontSizeMultiplier={1.2}
          style={[
            s.mono,
            ARROWS.includes(label) && styles.arrow,
            { color: down ? colors.bg : colors.ink },
          ]}
        >
          {label}
        </Text>
      </Pressable>
    </Rounded>
  );
  return (
    <View style={styles.keys}>
      <ScrollView
        horizontal
        keyboardShouldPersistTaps="always"
        showsHorizontalScrollIndicator={false}
        contentContainerStyle={styles.keyList}
      >
        {KEYS.map(({ name, label, key: pressed, held: withKeys, text, hold }) =>
          key(
            name,
            label,
            () => {
              if (hold) onHold(hold);
              else if (text) onText(text);
              else if (pressed) onKey(pressed, withKeys ?? []);
            },
            hold && held.includes(hold),
          ),
        )}
        {key('Paste', 'Paste', onPaste)}
      </ScrollView>
      <Corner icon="down" label="Stop typing" onPress={onDone} />
    </View>
  );
}

function StateMark({ state }: { state: TerminalTab['state'] }) {
  const { colors } = useTheme();
  if (state === 'working')
    return (
      <Spin
        on
        style={[
          styles.mark,
          styles.ring,
          { borderColor: colors.accent },
          styles.openRing,
        ]}
      />
    );
  if (state === 'idle')
    return (
      <View style={[styles.mark, styles.ring, { borderColor: colors.good }]} />
    );
  return (
    <View
      style={[
        styles.mark,
        { backgroundColor: state === 'waiting' ? colors.wait : colors.danger },
      ]}
    />
  );
}

function PillTab({
  label,
  selected,
  state,
  onPress,
  children,
}: {
  label: string;
  selected?: boolean;
  state?: TerminalTab['state'];
  onPress(): void;
  children: React.ReactNode;
}) {
  const { colors } = useTheme();
  const asks = state === 'waiting' || state === 'failed';
  return (
    <Rounded radius={19}>
      <Pressable
        accessibilityRole="tab"
        accessibilityLabel={
          state === 'waiting' ? `${label}, waiting for you` : label
        }
        accessibilityState={{ selected: !!selected }}
        android_ripple={{ color: colors.line }}
        onPress={onPress}
        style={[styles.pillTab, selected && { backgroundColor: colors.tint }]}
      >
        {children}
        {asks ? (
          <View
            style={[
              styles.badge,
              {
                backgroundColor:
                  state === 'waiting' ? colors.wait : colors.danger,
              },
            ]}
          />
        ) : null}
      </Pressable>
    </Rounded>
  );
}

function Round({
  label,
  onPress,
  children,
}: {
  label: string;
  onPress(): void;
  children: React.ReactNode;
}) {
  const { colors } = useTheme();
  return (
    <Rounded radius={23}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={label}
        android_ripple={{ color: colors.line }}
        onPress={onPress}
        style={[
          styles.round,
          { backgroundColor: colors.raised, borderColor: colors.line },
        ]}
      >
        {children}
      </Pressable>
    </Rounded>
  );
}

function Corner({
  icon,
  label,
  onPress,
}: {
  icon: React.ComponentProps<typeof Icon>['name'];
  label: string;
  onPress(): void;
}) {
  const { colors } = useTheme();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      android_ripple={{ color: colors.line, borderless: true, radius: 22 }}
      onPress={onPress}
      style={styles.corner}
    >
      <Icon name={icon} size={22} color={colors.ink} />
    </Pressable>
  );
}

const styles = StyleSheet.create({
  page: { backgroundColor: SCREEN.background, elevation: 24 },
  header: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 8,
    minHeight: 56,
    paddingHorizontal: 4,
  },
  corner: {
    width: 48,
    height: 48,
    alignItems: 'center',
    justifyContent: 'center',
  },
  note: { flexDirection: 'row', alignItems: 'center', gap: 6 },
  noteText: { flexShrink: 1 },
  mark: { width: 8, height: 8, borderRadius: 4 },
  ring: { borderWidth: 1.5 },
  openRing: { borderRightColor: 'transparent' },
  body: { flex: 1 },
  row: { flexDirection: 'row' },
  screen: {
    flex: 1,
    width: '100%',
    marginHorizontal: 'auto',
    paddingHorizontal: 8,
    overflow: 'hidden',
  },
  terminal: { flex: 1 },
  cardFrame: { paddingHorizontal: 12, paddingTop: 8 },
  cardBeside: { width: 340, alignSelf: 'flex-end' },
  card: { borderWidth: 1, borderRadius: 14, padding: 14, gap: 10 },
  cardHost: { flexDirection: 'row', alignItems: 'center', gap: 6 },
  cardTitle: { fontSize: 16, letterSpacing: -0.4 },
  command: { padding: 10, borderRadius: 7 },
  choices: { flexDirection: 'row', flexWrap: 'wrap', gap: 8 },
  bar: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 8,
    paddingHorizontal: 12,
    paddingVertical: 8,
  },
  pill: { flexShrink: 1, borderWidth: 1, borderRadius: 23, overflow: 'hidden' },
  pillTabs: { padding: 3, gap: 2 },
  pillTab: {
    minWidth: 46,
    height: 38,
    paddingHorizontal: 12,
    borderRadius: 19,
    alignItems: 'center',
    justifyContent: 'center',
  },
  badge: {
    position: 'absolute',
    top: 6,
    right: 8,
    width: 8,
    height: 8,
    borderRadius: 4,
  },
  round: {
    minWidth: 46,
    height: 46,
    paddingHorizontal: 13,
    borderWidth: 1,
    borderRadius: 23,
    alignItems: 'center',
    justifyContent: 'center',
  },
  keys: { flexDirection: 'row', alignItems: 'center' },
  keyList: {
    alignItems: 'center',
    gap: 6,
    paddingHorizontal: 8,
    paddingVertical: 5,
  },
  arrow: { fontSize: 19, lineHeight: 22 },
  key: {
    minWidth: 42,
    height: 40,
    paddingHorizontal: 10,
    borderRadius: 8,
    alignItems: 'center',
    justifyContent: 'center',
  },
});
