import React, {
  createContext,
  useContext,
  useEffect,
  useRef,
  useState,
} from 'react';
import {
  AccessibilityInfo,
  Animated,
  Easing,
  type StyleProp,
  type ViewStyle,
} from 'react-native';

/**
 * How things move in the app. Short and quiet: a page gives way to the next, a sheet rises, a new line settles into
 * the conversation, a working mark turns. Only position and see-through-ness move, on the phone's own drawing thread,
 * so a busy app does not stutter. Nothing waits for a movement: a press counts at once and the movement follows it.
 * With the phone's "Remove animations" setting on, nothing moves: things are simply there.
 */
export const motion = {
  /** No movement at all: set by tests, and the same as the phone's "Remove animations". */
  still: false,
  /** An arrow turning, a mark changing. */
  quick: 150,
  /** A new card or line landing in its place. */
  settle: 220,
  /** A page or a sheet coming in. */
  page: 300,
  /** A page giving way. The next one waits this long, so the two are never seen through each other. */
  leave: 90,
  /** A sheet sinking away. */
  sink: 200,
};

/** Comes in fast and settles: Material's standard decelerate. */
export const arriving = Easing.bezier(0, 0, 0, 1);
/** Leaves without lingering: Material's standard accelerate. */
export const leaving = Easing.bezier(0.3, 0, 1, 1);
/** Goes from one place to another: sets off gently and takes its time to settle. Material's standard curve. */
export const passing = Easing.bezier(0.2, 0, 0, 1);

const Stillness = createContext<boolean | undefined>(undefined);

/** Follows the phone's "Remove animations" setting for everything inside. */
export function Motion({ children }: { children: React.ReactNode }) {
  const [reduced, setReduced] = useState(false);
  useEffect(() => {
    let active = true;
    AccessibilityInfo.isReduceMotionEnabled().then(
      value => {
        if (active) setReduced(value);
      },
      () => {},
    );
    const watch = AccessibilityInfo.addEventListener(
      'reduceMotionChanged',
      setReduced,
    );
    return () => {
      active = false;
      watch?.remove();
    };
  }, []);
  return (
    <Stillness.Provider value={motion.still || reduced}>
      {children}
    </Stillness.Provider>
  );
}

export const useStill = () => useContext(Stillness) ?? motion.still;

/**
 * Something that was open keeps its place on the screen for `ms` after it closed, so it can be seen leaving.
 * With no movement it is gone at once.
 */
export function useLinger(open: boolean, ms: number) {
  const still = useStill();
  const [lingering, setLingering] = useState(false);
  const was = useRef(open);
  // The draw in which it closes already counts: it is not taken away and put back.
  const closedNow = was.current && !open;
  useEffect(() => {
    if (was.current === open) return;
    was.current = open;
    setLingering(!open && !still);
  }, [open, still]);
  useEffect(() => {
    if (!lingering) return;
    if (still) {
      setLingering(false);
      return;
    }
    const timer = setTimeout(() => setLingering(false), ms);
    return () => clearTimeout(timer);
  }, [lingering, still, ms]);
  return open || (!still && (closedNow || lingering));
}

/**
 * A value that follows `to`: at once with no movement, else over the time and curve given. A value that is already
 * where it should be starts nothing, so a thing that does not move costs nothing.
 */
export function useGlide(
  to: number,
  { from = to, ms = motion.settle, curve = arriving } = {},
) {
  const still = useStill();
  const [value] = useState(() => new Animated.Value(still ? to : from));
  // Where the value rests. Not a number while it is on its way.
  const rest = useRef(still ? to : from);
  useEffect(() => {
    if (still) {
      rest.current = to;
      value.setValue(to);
      return;
    }
    if (rest.current === to) return;
    rest.current = NaN;
    const run = Animated.timing(value, {
      toValue: to,
      duration: ms,
      easing: curve,
      useNativeDriver: true,
    });
    run.start(({ finished }) => {
      if (finished) rest.current = to;
    });
    return () => run.stop();
  }, [to, still, ms, curve, value]);
  return value;
}

/** Lets a thing settle in when it first shows: a short rise and a fade. With `on` false it is simply there. */
export function Appear({
  on = true,
  rise = 8,
  style,
  testID,
  children,
}: {
  on?: boolean;
  rise?: number;
  style?: StyleProp<ViewStyle>;
  testID?: string;
  children: React.ReactNode;
}) {
  const shown = useGlide(1, { from: on ? 0 : 1 });
  return (
    <Animated.View
      testID={testID}
      style={[
        style,
        {
          opacity: shown,
          transform: [
            {
              translateY: shown.interpolate({
                inputRange: [0, 1],
                outputRange: [rise, 0],
              }),
            },
          ],
        },
      ]}
    >
      {children}
    </Animated.View>
  );
}

/** A small bounce when `mark` changes after the first draw: a clock that became a tick, Stop that became Send. */
export function Pop({
  mark,
  style,
  children,
}: {
  mark: string;
  style?: StyleProp<ViewStyle>;
  children: React.ReactNode;
}) {
  const still = useStill();
  const [size] = useState(() => new Animated.Value(1));
  const before = useRef(mark);
  useEffect(() => {
    if (before.current === mark) return;
    before.current = mark;
    if (still) return;
    size.setValue(0.6);
    const run = Animated.timing(size, {
      toValue: 1,
      duration: motion.settle,
      easing: Easing.out(Easing.back(2)),
      useNativeDriver: true,
    });
    // Cut short, it is at its full size all the same.
    run.start(({ finished }) => {
      if (!finished) size.setValue(1);
    });
    return () => run.stop();
  }, [mark, still, size]);
  return (
    <Animated.View style={[style, { transform: [{ scale: size }] }]}>
      {children}
    </Animated.View>
  );
}

/** Turns without end while `on`: the mark of work going on. It rests when the phone asks for no animations. */
export function Spin({
  on,
  style,
  children,
}: {
  on: boolean;
  style?: StyleProp<ViewStyle>;
  children?: React.ReactNode;
}) {
  const still = useStill();
  const [turn] = useState(() => new Animated.Value(0));
  useEffect(() => {
    if (!on || still) {
      turn.setValue(0);
      return;
    }
    const loop = Animated.loop(
      Animated.timing(turn, {
        toValue: 1,
        duration: 1100,
        easing: Easing.linear,
        isInteraction: false,
        useNativeDriver: true,
      }),
    );
    loop.start();
    return () => loop.stop();
  }, [on, still, turn]);
  return (
    <Animated.View
      accessible={false}
      accessibilityElementsHidden
      importantForAccessibility="no-hide-descendants"
      style={[
        style,
        {
          transform: [
            {
              rotate: turn.interpolate({
                inputRange: [0, 1],
                outputRange: ['0deg', '360deg'],
              }),
            },
          ],
        },
      ]}
    >
      {children}
    </Animated.View>
  );
}

/** A fold's arrow: it points right while the fold is shut and turns down as it opens. */
export function Turn({
  open,
  children,
}: {
  open: boolean;
  children: React.ReactNode;
}) {
  const turned = useGlide(open ? 1 : 0, { ms: motion.quick });
  return (
    <Animated.View
      style={{
        transform: [
          {
            rotate: turned.interpolate({
              inputRange: [0, 1],
              outputRange: ['0deg', '90deg'],
            }),
          },
        ],
      }}
    >
      {children}
    </Animated.View>
  );
}
