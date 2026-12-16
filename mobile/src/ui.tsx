import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import {
  Animated,
  Keyboard,
  Modal,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  useColorScheme,
  useWindowDimensions,
  View,
  type StyleProp,
  type ViewStyle,
} from 'react-native';
import { SafeAreaInsetsContext } from 'react-native-safe-area-context';
import {
  arriving,
  leaving,
  motion,
  useGlide,
  useLinger,
  useStill,
} from './motion';

const font = {
  regular: 'Togle-Text-Regular',
  semibold: 'Togle-Text-Semibold',
  bold: 'Togle-Text-Bold',
  display: 'Togle-Display-Bold',
};

const light = {
  bg: '#eef0f5',
  surface: '#fff',
  ink: '#161a24',
  muted: '#586076',
  line: '#d3d8e2',
  accent: '#4350cf',
  tint: '#e4e7ff',
  wait: '#955c06',
  amber: '#fcefd3',
  good: '#08735c',
  green: '#d6f0e7',
  danger: '#b92d2d',
  dangerSoft: '#fde0e0',
  raised: '#e8ebf2',
};
const dark: typeof light = {
  bg: '#0f1115',
  surface: '#171b23',
  ink: '#e9ecf5',
  muted: '#a0a7bc',
  line: '#2b3142',
  accent: '#98a5ff',
  tint: '#20264d',
  wait: '#e5b865',
  amber: '#352a10',
  good: '#55d3b6',
  green: '#0f322c',
  danger: '#ff7a7a',
  dangerSoft: '#3a2026',
  raised: '#1e2330',
};

// Sizes and weights are those of the product design's Android pages. A phone control is 48 high.
const makeTheme = (colors: typeof light, isDark: boolean) => ({
  colors,
  isDark,
  s: StyleSheet.create({
    fill: { flex: 1, backgroundColor: colors.bg },
    page: { paddingTop: 32, paddingBottom: 26, gap: 14 },
    header: {
      minHeight: 60,
      alignItems: 'center',
      flexDirection: 'row',
      justifyContent: 'space-between',
      backgroundColor: colors.surface,
      borderBottomWidth: 1,
      borderColor: colors.line,
    },
    logo: { width: 32, height: 32, borderRadius: 8 },
    wordmark: {
      color: colors.ink,
      fontSize: 23,
      fontFamily: font.display,
      letterSpacing: -1,
    },
    topRow: { flexDirection: 'row', alignItems: 'center', gap: 8 },
    block: {
      backgroundColor: colors.surface,
      borderWidth: 1,
      borderColor: colors.line,
      borderRadius: 10,
      padding: 18,
      gap: 12,
    },
    h1: {
      fontSize: 32,
      fontFamily: font.display,
      letterSpacing: -1.4,
      color: colors.ink,
    },
    // A card's or a sheet's heading.
    h2: {
      fontSize: 20,
      fontFamily: font.display,
      letterSpacing: -0.5,
      color: colors.ink,
    },
    // A computer's name on its card.
    device: {
      fontSize: 18,
      fontFamily: font.display,
      letterSpacing: -0.45,
      color: colors.ink,
    },
    // The name of a row: a session, a waiting request.
    title: {
      fontSize: 15,
      lineHeight: 20,
      fontFamily: font.semibold,
      letterSpacing: -0.35,
      color: colors.ink,
    },
    section: {
      fontSize: 12,
      fontFamily: font.semibold,
      letterSpacing: 0.84,
      color: colors.muted,
      textTransform: 'uppercase',
    },
    text: {
      fontSize: 15,
      lineHeight: 22,
      color: colors.ink,
      fontFamily: font.regular,
    },
    // What was said in a conversation.
    message: {
      fontSize: 14,
      lineHeight: 22,
      color: colors.ink,
      fontFamily: font.regular,
    },
    // The line under a page's heading.
    subtitle: {
      fontSize: 14,
      lineHeight: 20,
      color: colors.muted,
      fontFamily: font.regular,
    },
    secondary: {
      fontSize: 13,
      lineHeight: 20,
      color: colors.muted,
      fontFamily: font.regular,
    },
    // The small grey line under a row's name, and readings.
    meta: {
      fontSize: 12,
      lineHeight: 17,
      color: colors.muted,
      fontFamily: font.regular,
    },
    label: { fontSize: 13, fontFamily: font.semibold, color: colors.ink },
    small: { fontSize: 12, fontFamily: font.semibold, color: colors.muted },
    tiny: {
      fontSize: 11,
      lineHeight: 16,
      fontFamily: font.semibold,
      color: colors.muted,
    },
    semibold: { fontFamily: font.semibold },
    mono: { fontFamily: Platform.OS === 'ios' ? 'Menlo' : 'monospace', fontSize: 13 },
    strong: { fontFamily: font.semibold, color: colors.ink },
    field: {
      minHeight: 48,
      borderColor: colors.line,
      borderWidth: 1,
      borderRadius: 10,
      backgroundColor: colors.surface,
      color: colors.ink,
      paddingHorizontal: 13,
      fontSize: 16,
      fontFamily: font.regular,
    },
    button: {
      minHeight: 48,
      paddingHorizontal: 15,
      paddingVertical: 10,
      borderRadius: 10,
      alignItems: 'center',
      justifyContent: 'center',
      borderWidth: 1,
      borderColor: colors.line,
      backgroundColor: colors.surface,
    },
    buttonText: {
      fontSize: 14,
      lineHeight: 19,
      fontFamily: font.bold,
      textAlign: 'center',
      color: colors.ink,
    },
    primary: { backgroundColor: colors.ink, borderColor: colors.ink },
    primaryText: { color: colors.bg },
    link: {
      backgroundColor: 'transparent',
      borderColor: 'transparent',
      paddingHorizontal: 7,
    },
    linkText: { color: colors.accent },
    dangerText: { color: colors.danger },
    loading: {
      flex: 1,
      alignItems: 'center',
      justifyContent: 'center',
      gap: 12,
    },
    error: {
      color: colors.danger,
      fontSize: 13,
      lineHeight: 19,
      fontFamily: font.regular,
    },
    grow: { flex: 1, minWidth: 0 },
    actions: {
      flexDirection: 'row',
      alignItems: 'center',
      flexWrap: 'wrap',
      gap: 8,
    },
    panel: {
      borderWidth: 1,
      borderColor: colors.line,
      backgroundColor: colors.surface,
      borderRadius: 10,
      overflow: 'hidden',
    },
    divider: { borderTopWidth: 1, borderColor: colors.line },
    sheet: {
      backgroundColor: colors.surface,
      borderTopLeftRadius: 16,
      borderTopRightRadius: 16,
      maxHeight: '100%',
      flexShrink: 1,
      overflow: 'hidden',
    },
  }),
});
const Theme = createContext(makeTheme(light, false));
export const useTheme = () => useContext(Theme);

/** The phone's light or dark colours for everything inside. With `always`, one page keeps to its own. */
export function Palette({
  always,
  children,
}: {
  always?: 'dark';
  children: React.ReactNode;
}) {
  const scheme = useColorScheme();
  const isDark = (always ?? scheme) === 'dark';
  const value = useMemo(
    () => makeTheme(isDark ? dark : light, isDark),
    [isDark],
  );
  return <Theme.Provider value={value}>{children}</Theme.Provider>;
}

/** The room beside a page: 16 on a phone, a little less on a narrow one, up to 38 on a tablet. */
export function useGutter() {
  const { width } = useWindowDimensions();
  return width <= 390 ? 12 : Math.round(Math.min(38, Math.max(16, width / 25)));
}

const NO_INSETS = { top: 0, bottom: 0, left: 0, right: 0 };

/** The room the status bar and the gesture bar take. The app draws under both and keeps its content out of them. */
export function useInsets() {
  return useContext(SafeAreaInsetsContext) ?? NO_INSETS;
}

/**
 * The room the keyboard takes at the bottom of a view, measured on the screen. The app draws edge to edge, and there
 * neither Android nor iOS moves a view out of the keyboard's way: a view that holds a text box gives this much room at
 * its own bottom (`paddingBottom: space`), so the box stays above the keys. The view takes `ref` and `onLayout`.
 */
export function useKeyboardSpace() {
  const ref = useRef<React.ComponentRef<typeof View>>(null);
  const top = useRef<number | undefined>(undefined);
  const [space, setSpace] = useState(0);
  const fit = useCallback(() => {
    const view = ref.current;
    const keyboardTop = top.current;
    if (keyboardTop === undefined || !view) {
      setSpace(0);
      return;
    }
    view.measureInWindow((_x, y, _width, height) => {
      // The keyboard may have gone, or moved, while the view was being measured.
      if (top.current === keyboardTop)
        setSpace(Math.max(0, Math.round(y + height - keyboardTop)));
    });
  }, []);
  useEffect(() => {
    const ios = Platform.OS === 'ios';
    const shown = Keyboard.addListener(
      ios ? 'keyboardWillChangeFrame' : 'keyboardDidShow',
      event => {
        top.current = event.endCoordinates.screenY;
        fit();
      },
    );
    const hidden = Keyboard.addListener(
      ios ? 'keyboardWillHide' : 'keyboardDidHide',
      () => {
        top.current = undefined;
        fit();
      },
    );
    return () => {
      top.current = undefined;
      shown.remove();
      hidden.remove();
    };
  }, [fit]);
  return { ref, space, onLayout: fit };
}

/** True once `on` has lasted a quarter of a second: a wait shorter than that shows no sign at all, so nothing blinks. */
export function useLate(on: boolean, ms = 250) {
  const [late, setLate] = useState(false);
  useEffect(() => {
    if (!on) {
      setLate(false);
      return;
    }
    const timer = setTimeout(() => setLate(true), ms);
    return () => clearTimeout(timer);
  }, [on, ms]);
  return on && late;
}

/** A page's heading grows with the window: 32 on a phone, up to 46 on a tablet. */
export function usePageTitle() {
  const { s } = useTheme();
  const { width } = useWindowDimensions();
  const size = Math.round(Math.min(46, Math.max(32, width / 20)));
  return [s.h1, { fontSize: size, letterSpacing: -0.045 * size }];
}

export function Button({
  title,
  onPress,
  primary,
  link,
  danger,
  disabled,
  accessibilityLabel,
  testID,
  style,
}: {
  title: string;
  onPress(): void;
  primary?: boolean;
  link?: boolean;
  danger?: boolean;
  disabled?: boolean;
  accessibilityLabel?: string;
  testID?: string;
  style?: StyleProp<ViewStyle>;
}) {
  const { s, colors, isDark } = useTheme();
  return (
    <Rounded style={style}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={accessibilityLabel}
        accessibilityState={{ disabled: !!disabled }}
        disabled={disabled}
        onPress={onPress}
        testID={testID}
        // A press answers under the finger: Android's ripple there, a dimming on an iPhone.
        android_ripple={{
          color: !primary
            ? colors.line
            : isDark
            ? 'rgba(0,0,0,.2)'
            : 'rgba(255,255,255,.24)',
        }}
        style={({ pressed }) => [
          s.button,
          primary && s.primary,
          link && s.link,
          disabled ? pressStyles.off : dimmed(pressed),
        ]}
      >
        <Text
          style={[
            s.buttonText,
            primary && s.primaryText,
            link && s.linkText,
            danger && s.dangerText,
          ]}
        >
          {title}
        </Text>
      </Pressable>
    </Rounded>
  );
}

/**
 * A frame around a pressable thing with rounded corners. Android draws a touch ripple as a rectangle, whatever the
 * corners of the thing pressed: the frame, with the same corners, cuts the ripple to the shape. Where the thing sits
 * (its margins, its place in a row) is said on the frame.
 */
export function Rounded({
  radius = 10,
  style,
  children,
}: {
  radius?: number;
  style?: StyleProp<ViewStyle>;
  children: React.ReactNode;
}) {
  return (
    <View style={[pressStyles.frame, { borderRadius: radius }, style]}>
      {children}
    </View>
  );
}

/** What a failure says, or other words when it says nothing. */
export const wordsOf = (failure: unknown, otherwise: string) =>
  failure instanceof Error ? failure.message : otherwise;

export function ErrorMessage({ message }: { message: string }) {
  const { s } = useTheme();
  return message ? (
    <Text accessibilityRole="alert" style={s.error}>
      {message}
    </Text>
  ) : null;
}

export function Block({
  children,
  style,
}: {
  children: React.ReactNode;
  style?: StyleProp<ViewStyle>;
}) {
  const { s } = useTheme();
  return <View style={[s.block, style]}>{children}</View>;
}

/**
 * A sheet from the bottom on a phone, a box in the middle on a tablet; either stays above the keyboard. On a phone it
 * comes up from below the screen's edge, whole and solid, while the page behind it dims, and goes back down when it is
 * closed; the box on a tablet fades in a little below its place. Closing counts at the press: with `open` given, the
 * sheet only stays drawn for the moment it takes to leave, holding what it held last.
 */
export function Sheet({
  open = true,
  onClose,
  children,
}: {
  open?: boolean;
  onClose(): void;
  children: React.ReactNode;
}) {
  // A little longer than the sinking takes: the sheet is never taken away while it can still be seen.
  const drawn = useLinger(open, motion.sink + 60);
  const held = useRef(children);
  if (open) held.current = children;
  if (!drawn) return null;
  return (
    <SheetFrame open={open} onClose={onClose}>
      {held.current}
    </SheetFrame>
  );
}

/**
 * The sheet while it is drawn. Each time it starts from below, unseen. How far below is its own height, known once it
 * has been laid out. Should that word not come, the window's height is taken after a moment: a sheet always shows.
 */
function SheetFrame({
  open,
  onClose,
  children,
}: {
  open: boolean;
  onClose(): void;
  children: React.ReactNode;
}) {
  const { s, colors } = useTheme();
  const insets = useInsets();
  const keyboard = useKeyboardSpace();
  const { width, height } = useWindowDimensions();
  const wide = width > 600;
  const still = useStill();
  const [fall] = useState(() => new Animated.Value(height));
  const [measured, setMeasured] = useState(false);
  useEffect(() => {
    if (still) return;
    const late = setTimeout(() => setMeasured(true), 150);
    return () => clearTimeout(late);
  }, [still]);
  const shown = useGlide(open && (measured || still) ? 1 : 0, {
    from: 0,
    ms: open ? motion.page : motion.sink,
    curve: open ? arriving : leaving,
  });
  return (
    <Modal transparent animationType="none" onRequestClose={onClose}>
      <View
        ref={keyboard.ref}
        onLayout={keyboard.onLayout}
        // A sheet on its way out takes no more presses: what was pressed in it counted once.
        pointerEvents={open ? 'auto' : 'none'}
        style={[
          sheetStyles.frame,
          wide && sheetStyles.middle,
          {
            paddingTop: Math.max(8, insets.top),
            paddingBottom: keyboard.space || (wide ? Math.max(8, insets.bottom) : 0),
            paddingLeft: insets.left,
            paddingRight: insets.right,
          },
        ]}
      >
        <Animated.View
          style={[
            StyleSheet.absoluteFill,
            sheetStyles.scrim,
            { opacity: shown },
          ]}
        />
        <Pressable
          accessible={false}
          importantForAccessibility="no"
          onPress={onClose}
          style={StyleSheet.absoluteFill}
        />
        <Animated.View
          onLayout={event => {
            fall.setValue(event.nativeEvent.layout.height);
            setMeasured(true);
          }}
          style={[
            s.sheet,
            wide
              ? [
                  sheetStyles.box,
                  { borderColor: colors.line },
                  {
                    opacity: shown,
                    transform: [
                      {
                        translateY: shown.interpolate({
                          inputRange: [0, 1],
                          outputRange: [16, 0],
                        }),
                      },
                    ],
                  },
                ]
              : {
                  // Unseen only while it waits below the edge; solid from its first step up.
                  opacity: shown.interpolate({
                    inputRange: [0, 0.01, 1],
                    outputRange: [0, 1, 1],
                  }),
                  transform: [
                    {
                      translateY: Animated.multiply(
                        shown.interpolate({
                          inputRange: [0, 1],
                          outputRange: [1, 0],
                        }),
                        fall,
                      ),
                    },
                  ],
                },
          ]}
          accessibilityViewIsModal
        >
          <ScrollView
            style={sheetStyles.scroll}
            keyboardShouldPersistTaps="handled"
            contentContainerStyle={[
              sheetStyles.content,
              wide ? sheetStyles.boxContent : { paddingBottom: 18 + (keyboard.space ? 0 : insets.bottom) },
            ]}
          >
            {children}
          </ScrollView>
        </Animated.View>
      </View>
    </Modal>
  );
}

const pressStyles = StyleSheet.create({
  off: { opacity: 0.5 },
  down: { opacity: 0.72 },
  frame: { overflow: 'hidden' },
});

/** How a pressed thing looks where there is no ripple under the finger (an iPhone): a little dimmer. */
export const dimmed = (pressed: boolean) =>
  pressed && Platform.OS !== 'android' && pressStyles.down;

const sheetStyles = StyleSheet.create({
  frame: { flex: 1, justifyContent: 'flex-end' },
  scrim: { backgroundColor: 'rgba(17,20,43,.43)' },
  middle: { justifyContent: 'center', alignItems: 'center' },
  scroll: { flexGrow: 0, flexShrink: 1 },
  content: { paddingHorizontal: 16, paddingTop: 18, gap: 13 },
  boxContent: { padding: 21, paddingHorizontal: 21, paddingTop: 21 },
  box: {
    width: 430,
    maxWidth: '100%',
    borderWidth: 1,
    borderTopLeftRadius: 20,
    borderTopRightRadius: 20,
    borderBottomLeftRadius: 20,
    borderBottomRightRadius: 20,
  },
});
