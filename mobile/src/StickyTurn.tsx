import React, { useMemo, useState } from 'react';
import { Animated, Platform, StyleSheet, Text, View, type LayoutChangeEvent, type NativeScrollEvent, type NativeSyntheticEvent } from 'react-native';
import { chatTurns } from '../../src/shared/chat-turns';
import { useTheme } from './ui';

export type TurnPin = { offset: Animated.Value; maxHeight: number; background?: string; };

type MessageRow = { id: string; role: string; text: string };

export function useTurnScroll(thread: string, bottom?: React.RefObject<boolean>, threshold = 50) {
  const offset = useMemo(() => new Animated.Value(0), [thread]);
  const [height, setHeight] = useState(0);
  const track = useMemo(() => Animated.event(
    [{ nativeEvent: { contentOffset: { y: offset } } }], {
      useNativeDriver: Platform.OS !== 'web',
      listener: bottom ? (event: NativeSyntheticEvent<NativeScrollEvent>) => {
        const { contentSize, layoutMeasurement, contentOffset } = event.nativeEvent;
        bottom.current = contentSize.height - layoutMeasurement.height - contentOffset.y < threshold;
      } : undefined,
    },
  ), [offset, bottom, threshold]);
  return {
    pin: { offset, maxHeight: Math.min(136, height / 3) },
    scrollProps: {
      onScroll: track, scrollEventThrottle: 32, removeClippedSubviews: false,
      onLayout: (event: LayoutChangeEvent) => setHeight(event.nativeEvent.layout.height),
    },
  };
}

export function PromptTitle({ text }: { text: string }) {
  const { s, colors } = useTheme();
  return <View style={[styles.mine, { backgroundColor: colors.tint, borderLeftColor: colors.accent }]}>
    <Text style={s.text} selectable>{text}</Text>
  </View>;
}

export function StickyMessages<T extends MessageRow>({ rows, pin, render }: {
  rows: readonly T[];
  pin: TurnPin;
  render(row: T): React.ReactNode;
}) {
  return chatTurns(rows, m => m.role === 'user').map(group => {
    const [first, ...rest] = group;
    if (first.role !== 'user') return <React.Fragment key={first.id}>{group.map(render)}</React.Fragment>;
    return <StickyTurn key={first.id} pin={pin} gap={10} heading={render(first)}
      summary={first.text.replace(/\s+/g, ' ').trim()}>
      {rest.map(render)}
    </StickyTurn>;
  });
}

/** A direct child of the scrolling conversation. Its reply bounds the travel of its heading,
 * so an earlier heading slides out before the next one arrives. No JS work on scroll. */
export function StickyTurn({ pin, heading, summary, receipt, children, gap = 0 }: {
  pin: TurnPin;
  heading: React.ReactNode;
  summary: string;
  receipt?: React.ReactNode;
  children: React.ReactNode;
  gap?: number;
}) {
  const { colors, s } = useTheme();
  const [layout, setLayout] = useState({ y: 0, height: 0 });
  const [height, setHeight] = useState(0);
  const [lineHeight, setLineHeight] = useState(0);
  const compact = height > pin.maxHeight && pin.maxHeight >= 60;
  const sticky = height > 0 && height <= pin.maxHeight;
  const travel = Math.max(0, layout.height - (compact ? lineHeight : height));
  const translateY = useMemo(() => pin.offset.interpolate({
    inputRange: [layout.y, layout.y + Math.max(1, travel)],
    outputRange: [0, travel],
    extrapolate: 'clamp',
  }), [pin.offset, layout.y, travel]);
  const bottom = layout.y + height;
  const opacity = useMemo(() => pin.offset.interpolate({
    inputRange: [bottom, bottom + 1], outputRange: [0, 1], extrapolate: 'clamp',
  }), [pin.offset, bottom]);
  return (
    <View
      testID="turn-section"
      style={gap ? { gap } : undefined}
      onLayout={({ nativeEvent }) => {
        const { y, height } = nativeEvent.layout;
        setLayout(old => old.y === y && old.height === height ? old : { y, height });
      }}
    >
      <Animated.View
        testID="turn-heading"
        onLayout={({ nativeEvent }) => setHeight(nativeEvent.layout.height)}
        style={sticky ? { zIndex: 1, transform: [{ translateY }] } : undefined}
      >
        {/* Keep scrolling text out of the rounded corners and the gap under a pinned prompt. */}
        {sticky && pin.background && (
          <View pointerEvents="none" style={[StyleSheet.absoluteFill, { backgroundColor: pin.background, bottom: -6 }]} />
        )}
        {heading}
      </Animated.View>
      {children}
      {compact && (
        <Animated.View
          testID="pinned-prompt-line"
          onLayout={({ nativeEvent }) => setLineHeight(nativeEvent.layout.height)}
          pointerEvents="none" accessibilityElementsHidden importantForAccessibility="no-hide-descendants"
          style={[styles.summary, { opacity, transform: [{ translateY }],
            backgroundColor: colors.tint, borderColor: colors.line, borderLeftColor: colors.accent }]}
        >
          <Text style={[s.small, { color: colors.accent }]}>You</Text>
          <Text style={[s.grow, s.message]} numberOfLines={1}>{summary}</Text>
          {receipt}
        </Animated.View>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  mine: { borderRadius: 10, borderLeftWidth: 3, paddingVertical: 10, paddingHorizontal: 12 },
  summary: {
    position: 'absolute', top: 0, left: 0, right: 0, zIndex: 1,
    flexDirection: 'row', alignItems: 'center', gap: 8,
    borderWidth: 1, borderLeftWidth: 3, borderRadius: 10, paddingVertical: 9, paddingHorizontal: 12,
  },
});
