import React, { useEffect, useRef, useState } from 'react';
import {
  Alert,
  BackHandler,
  Keyboard,
  type GestureResponderEvent,
  Pressable,
  ScrollView,
  StatusBar,
  StyleSheet,
  Text,
  useWindowDimensions,
  View,
} from 'react-native';
import type { TerminalSize } from '../../src/shared/remote-terminal';
import { DARK_TERMINAL, LIGHT_TERMINAL } from '../../src/shared/terminal-colors';
import { AgentMark, Icon } from './icons';
import { Appear, Spin } from './motion';
import { needsLegacyTap } from './terminal';
import {
  TerminalView,
  type HeldKey,
  type TerminalHandle,
  type TerminalKey,
} from './TerminalView';
import {
  Button,
  Palette,
  Sheet,
  useInsets,
  useKeyboardSpace,
  useTheme,
} from './ui';

export type TerminalTab = {
  id: string;
  /** The pane name. Numbered shells use a short label on the tab bar. */
  label: string;
  agent?: string;
  title: string;
  state: 'working' | 'waiting' | 'idle' | 'failed' | 'stopped';
  note: string;
};

/** The view, as far as a feed needs it. */
export type TerminalScreen = Pick<TerminalHandle, 'write' | 'show'>;

/** The screen behind one tab: the computer's terminal, or a recorded one. */
export type TerminalFeed = {
  /** Another key is another screen, which the view starts afresh. */
  key: string;
  cols: number;
  rows?: number;
  /** The view is laid out in this grid. It takes what the terminal shows now, then each change. */
  watch(view: TerminalScreen, grid: TerminalSize): () => void;
  input?(text: string): void;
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
const SCREEN_INSET = 6;

/** One terminal at a time. A tap can start typing only while this pane has a writer. */
export function TerminalPage(props: {
  /** While Chat is in front, the grid stays live but takes no gestures, keys or Back actions. */
  visible?: boolean;
  tabs: TerminalTab[];
  open: string;
  feed?: TerminalFeed;
  /** A question over the terminal, in a card of its own. */
  card?: React.ReactNode;
  /** A live approval has no keyboard shortcut in the agent's prompt. */
  approvalId?: string;
  onOpen(id: string): void;
  /** Left out, there is no way to open another terminal here. */
  onAdd?(): void;
  /** The parent session already shows its title, status, view switch and navigation. */
  embedded?: boolean;
  onRemove?(): void;
  onChat(): void;
  onClose(): void;
  onTextSize?(step: 1 | -1): void;
  /** What else the menu offers for the terminal that is open. */
  actions?: { title: string; run(): void }[];
  /** Starts with the keyboard up: a terminal that was opened to type in. */
  typeAtOnce?: boolean;
  /** Words over the bar, with something to press when there is something to do. */
  notice?: { text: string; action?: { title: string; run(): void } };
}) {
  return (
    <Palette>
      <Page {...props} />
    </Palette>
  );
}

function Page({
  visible = true,
  tabs,
  open,
  feed,
  card,
  approvalId,
  onOpen,
  onAdd,
  embedded = false,
  onRemove,
  onChat,
  onClose,
  onTextSize,
  actions = [],
  typeAtOnce = false,
  notice,
}: React.ComponentProps<typeof TerminalPage>) {
  const { s, colors, isDark } = useTheme();
  const insets = useInsets();
  const keyboard = useKeyboardSpace();
  const terminal = useRef<TerminalHandle>(null);
  const tabStrip = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const [focused, setFocused] = useState<string>();
  const canType = visible && !!feed?.input;
  const typing = canType && focused === open;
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
    if (!visible) {
      setMenu(false);
      return;
    }
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      close.current();
      return true;
    });
    // Putting the keyboard away ends typing.
    const away = Keyboard.addListener('keyboardDidHide', () => {
      if (!asking.current) setFocused(undefined);
    });
    return () => {
      back.remove();
      away.remove();
    };
  }, [visible]);
  useEffect(() => {
    setFocused(typeAtOnce && canType ? open : undefined);
  }, [open, typeAtOnce, canType]);
  useEffect(() => {
    if (visible && approvalId) setFocused(undefined);
  }, [visible, approvalId]);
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
      { userInterfaceStyle: isDark ? 'dark' : 'light' },
    );
  }
  const choose = (run: () => void) => () => {
    setMenu(false);
    run();
  };
  const requestInput = () => {
    if (canType && !menu && !asking.current) setFocused(open);
  };
  // Earlier runtime 3 installs can receive this bundle before the native tap event.
  const legacyTap = useRef<{ x: number; y: number; at: number } | undefined>(undefined);
  const moved = ({ nativeEvent: e }: GestureResponderEvent) => {
    const tap = legacyTap.current;
    return !tap || e.touches.length > 1 || Math.hypot(e.pageX - tap.x, e.pageY - tap.y) > 8;
  };
  const screen = feed ? (
    <Screen
      key={feed.key}
      feed={feed}
      name={tab.title}
      terminal={terminal}
      typing={typing}
      held={held}
      onRequestInput={requestInput}
      onHeldUsed={() => setHeld([])}
      onUnsafePaste={askToPaste}
      onTextSize={onTextSize}
    />
  ) : null;
  return (
    <View
      ref={keyboard.ref}
      onLayout={keyboard.onLayout}
      style={[
        embedded ? s.fill : [StyleSheet.absoluteFill, styles.page],
        {
          backgroundColor: (isDark ? DARK_TERMINAL : LIGHT_TERMINAL).background,
          paddingTop: embedded ? 0 : insets.top,
          paddingBottom: embedded ? 0 : keyboard.space || insets.bottom,
          paddingLeft: embedded ? 0 : insets.left,
          paddingRight: embedded ? 0 : insets.right,
        },
      ]}
    >
      {!embedded && <>
      <StatusBar barStyle={isDark ? 'light-content' : 'dark-content'} />
      <View style={styles.header}>
        <Corner icon="left" label="Close the terminal" onPress={onClose} />
        <View style={[s.grow, styles.row, {alignItems:'center', gap:8}]}>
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
        </View>
        <Corner
          icon="more"
          label="Terminal options"
          onPress={() => setMenu(true)}
        />
      </View>
      </>}
      <View style={[styles.body, sideways && styles.row]}>
        <View
          {...(needsLegacyTap && canType && !typing && {
            onTouchStart: ({ nativeEvent: e }: GestureResponderEvent) => {
              legacyTap.current = e.touches.length === 1 ? { x: e.pageX, y: e.pageY, at: e.timestamp } : undefined;
            },
            onTouchMove: (e: GestureResponderEvent) => { if (moved(e)) legacyTap.current = undefined; },
            onTouchCancel: () => { legacyTap.current = undefined; },
            onTouchEnd: (e: GestureResponderEvent) => {
              const tap = legacyTap.current;
              legacyTap.current = undefined;
              if (tap && !e.nativeEvent.touches.length && e.nativeEvent.timestamp - tap.at < 300 &&
                  Math.hypot(e.nativeEvent.pageX - tap.x, e.nativeEvent.pageY - tap.y) <= 8) requestInput();
            },
          })}
          style={[
            styles.screen,
            feed && { maxWidth: feed.cols * WIDEST_CELL + 2 * SCREEN_INSET },
          ]}
        >
          {screen}
        </View>
        {card && !typing ? (
          <Appear
            rise={24}
            testID="terminal-card"
            style={[styles.cardFrame, sideways && styles.cardBeside]}
          >
            <View
              style={[
                styles.card,
                { backgroundColor: colors.surface, borderColor: colors.line },
              ]}
            >
              {card}
            </View>
          </Appear>
        ) : null}
      </View>
      {notice ? (
        <View style={styles.notice}>
          <Text accessibilityLiveRegion="polite" style={[s.secondary, styles.noticeText]}>
            {notice.text}
          </Text>
          {notice.action ? (
            <Button title={notice.action.title} onPress={notice.action.run} />
          ) : null}
        </View>
      ) : null}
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
          onDone={() => setFocused(undefined)}
        />
      ) : (
        <View style={[styles.bar, { borderColor: colors.line }]}>
          <ScrollView
            ref={tabStrip}
            horizontal
            style={styles.tabStrip}
            showsHorizontalScrollIndicator={false}
            accessibilityRole="tablist"
            contentContainerStyle={styles.tabs}
            onContentSizeChange={() => {
              if (tab.id === tabs[tabs.length - 1].id)
                tabStrip.current?.scrollToEnd({ animated: false });
            }}
          >
            {!embedded && (
              <PaneTab label="Chat" onPress={onChat}>
                <Icon name="geniChat" size={16} color={colors.muted} />
              </PaneTab>
            )}
            {tabs.map(item => {
              const selected = item.id === tab.id;
              const number = /^Terminal (\d+)$/.exec(item.label)?.[1];
              const ink = selected ? colors.accent : colors.muted;
              return (
                <PaneTab
                  key={item.id}
                  label={item.agent ? item.title : item.label}
                  selected={selected}
                  state={embedded || selected ? undefined : item.state}
                  onPress={() => onOpen(item.id)}
                >
                  {item.agent ? (
                    <AgentMark agent={item.agent} size={14} bare />
                  ) : number ? (
                    <Text style={[s.mono, styles.prompt, { color: ink }]}>{'>_'}</Text>
                  ) : null}
                  {(!item.agent || embedded) && (
                    <Text
                      numberOfLines={1}
                      maxFontSizeMultiplier={1.25}
                      style={[s.small, styles.tabText, { color: ink }]}
                    >
                      {number ?? item.label}
                    </Text>
                  )}
                </PaneTab>
              );
            })}
          </ScrollView>
          {onAdd && (
            <BarButton icon="plus" label={embedded ? 'Add terminal' : 'New terminal'} onPress={onAdd} />
          )}
          {onRemove && (
            <View style={styles.trailing}>
              <BarButton icon="close" label="Close pane" onPress={onRemove} />
            </View>
          )}
        </View>
      )}
      <Sheet open={menu} onClose={() => setMenu(false)}>
        <Text accessibilityRole="header" style={s.h2}>
          {tab.title}
        </Text>
        {onTextSize && <>
          <Button title="Larger text" onPress={() => onTextSize(1)} />
          <Button title="Smaller text" onPress={() => onTextSize(-1)} />
        </>}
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
  onRequestInput,
  onHeldUsed,
  onUnsafePaste,
  onTextSize,
}: {
  feed: TerminalFeed;
  name: string;
  terminal: React.RefObject<TerminalHandle | null>;
  typing: boolean;
  held: HeldKey[];
  onRequestInput(): void;
  onHeldUsed(): void;
  onUnsafePaste(): void;
  onTextSize?(step: 1 | -1): void;
}) {
  const leave = useRef<() => void>(undefined);
  useEffect(() => () => leave.current?.(), []);
  return (
    <TerminalView
      ref={terminal}
      accessibilityLabel={name}
      accessibilityHint={feed.input ? 'Tap to type in the terminal' : undefined}
      style={styles.terminal}
      cols={feed.cols}
      rows={feed.rows}
      typing={typing}
      modifiers={held}
      theme={useScreenColors()}
      onGrid={({ nativeEvent: { cols, rows } }) => {
        if (terminal.current)
          leave.current ??= feed.watch(terminal.current, { cols, rows });
      }}
      onRequestInput={needsLegacyTap ? undefined : onRequestInput}
      onInput={({ nativeEvent }) => {
        if (typing || nativeEvent.wheel === true) feed.input?.(nativeEvent.text);
      }}
      onModifiersUsed={onHeldUsed}
      onUnsafePaste={onUnsafePaste}
      onTextSize={({ nativeEvent }) =>
        onTextSize?.(nativeEvent.step > 0 ? 1 : -1)
      }
    />
  );
}

/** The terminal's colours in the phone's theme: those of the computer's terminal in the same theme. */
function useScreenColors() {
  const { isDark } = useTheme();
  const { named, contrast, ...colors } = isDark ? DARK_TERMINAL : LIGHT_TERMINAL;
  return { ...colors, palette: named, contrast };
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
    <Pressable
      key={name}
      accessibilityRole="button"
      accessibilityLabel={name}
      accessibilityState={down === undefined ? undefined : { selected: down }}
      onPress={press}
      style={styles.control}
    >
      {({ pressed }) => (
        <View
          style={[
            styles.key,
            (pressed || down) && { backgroundColor: colors.tint },
          ]}
        >
          <Text
            maxFontSizeMultiplier={1.2}
            style={[
              s.mono,
              styles.keyText,
              ARROWS.includes(label) && styles.arrow,
              { color: pressed || down ? colors.accent : colors.ink },
            ]}
          >
            {label}
          </Text>
        </View>
      )}
    </Pressable>
  );
  return (
    <View style={[styles.bar, { borderColor: colors.line }]}>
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
      <BarButton icon="down" label="Stop typing" onPress={onDone} />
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
  const ink = { waiting: colors.wait, failed: colors.danger, stopped: colors.muted };
  return <View style={[styles.mark, { backgroundColor: ink[state] }]} />;
}

function PaneTab({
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
    <Pressable
      accessibilityRole="tab"
      accessibilityLabel={state === 'waiting' ? `${label}, waiting for you` : label}
      accessibilityState={{ selected: !!selected }}
      onPress={onPress}
      style={styles.control}
    >
      {({ pressed }) => (
        <View style={[
          styles.tab,
          selected ? { backgroundColor: colors.tint } : pressed && { backgroundColor: colors.raised },
        ]}>
          {children}
          {asks && (
            <View style={[
              styles.badge,
              { backgroundColor: state === 'waiting' ? colors.wait : colors.danger },
            ]} />
          )}
        </View>
      )}
    </Pressable>
  );
}

function BarButton({
  icon,
  label,
  onPress,
}: {
  icon: 'plus' | 'close' | 'down';
  label: string;
  onPress(): void;
}) {
  const { colors } = useTheme();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={onPress}
      style={styles.control}
    >
      {({ pressed }) => (
        <View style={[styles.key, pressed && { backgroundColor: colors.raised }]}>
          <Icon name={icon} size={icon === 'close' ? 15 : 17} color={colors.muted} />
        </View>
      )}
    </Pressable>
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
  page: { elevation: 24 },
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
    minWidth: 0,
    paddingHorizontal: SCREEN_INSET,
    overflow: 'hidden',
  },
  terminal: { flex: 1, marginHorizontal: 6 },
  cardFrame: { paddingHorizontal: 12, paddingTop: 8 },
  cardBeside: { width: 340, alignSelf: 'flex-end' },
  card: { borderWidth: 1, borderRadius: 14, padding: 14, gap: 10 },
  notice: { alignItems: 'center', gap: 8, paddingHorizontal: 16, paddingTop: 8 },
  noticeText: { textAlign: 'center' },
  bar: {
    flexDirection: 'row',
    alignItems: 'center',
    borderTopWidth: StyleSheet.hairlineWidth,
    paddingHorizontal: 6,
  },
  tabStrip: { flexShrink: 1, flexGrow: 0 },
  tabs: { alignItems: 'center', gap: 2 },
  control: { minWidth: 40, height: 40, alignItems: 'center', justifyContent: 'center' },
  tab: {
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'center',
    minWidth: 36,
    height: 28,
    paddingHorizontal: 8,
    gap: 5,
    borderRadius: 6,
  },
  tabText: { maxWidth: 110 },
  prompt: { fontSize: 11, letterSpacing: -1 },
  badge: { position: 'absolute', top: 2, right: 2, width: 6, height: 6, borderRadius: 3 },
  trailing: { marginLeft: 'auto' },
  keyList: { alignItems: 'center' },
  keyText: { fontSize: 12 },
  arrow: { fontSize: 18, lineHeight: 22 },
  key: {
    minWidth: 36,
    height: 28,
    paddingHorizontal: 6,
    borderRadius: 6,
    alignItems: 'center',
    justifyContent: 'center',
  },
});
