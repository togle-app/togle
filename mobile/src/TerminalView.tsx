import type React from 'react';
import { requireNativeView } from 'expo';
import type { StyleProp, ViewStyle } from 'react-native';

export type HeldKey = 'ctrl' | 'alt' | 'shift';
export type TerminalKey =
  | 'escape'
  | 'tab'
  | 'enter'
  | 'backspace'
  | 'up'
  | 'down'
  | 'left'
  | 'right'
  | 'home'
  | 'end'
  | 'pageUp'
  | 'pageDown';

export type TerminalHandle = {
  /** What the program printed. */
  write(text: string): Promise<void>;
  /** A whole screen in place of what is there. A compressed one is base64 of a raw deflate stream. */
  show(screen: string, compressed: boolean): Promise<void>;
  /** Text as if it came from the keyboard. */
  type(text: string): Promise<void>;
  /** A named key, or one character for a chord such as Ctrl+C. */
  press(key: TerminalKey | string, held: HeldKey[]): Promise<void>;
  /** Pastes what was copied. Several lines wait for a yes: the view raises onUnsafePaste, then takes paste(true). */
  paste(confirmed: boolean): Promise<void>;
};

type TerminalViewProps = {
  ref?: React.Ref<TerminalHandle>;
  style?: StyleProp<ViewStyle>;
  accessibilityLabel?: string;
  accessibilityHint?: string;
  /** The terminal's columns. The text is sized so that they fill the width. */
  cols: number;
  /** Its rows. Left out, the view takes as many as fit. */
  rows?: number;
  /** Whether keys go to the terminal. While it is off, the view only shows. */
  typing: boolean;
  /** Ctrl and Alt held for the next key. */
  modifiers: HeldKey[];
  theme: {
    foreground: string;
    background: string;
    cursor: string;
    selection: string;
    /** The first of the 256 colours a program can name. */
    palette?: readonly string[];
    /** The least contrast each letter keeps with its background, as WCAG counts it. */
    contrast?: number;
  };
  /** The view is laid out and takes output. Comes again when the grid changes. */
  onGrid(event: { nativeEvent: { cols: number; rows: number } }): void;
  /** A single tap on the terminal. The page decides whether this pane accepts input. */
  onRequestInput?(): void;
  /** A key or a wheel event encoded by the terminal. Only a wheel may pass without keyboard focus. */
  onInput(event: { nativeEvent: { text: string; data: string; wheel?: true } }): void;
  /** A pinch: 1 asks for larger text, -1 for smaller. */
  onTextSize(event: { nativeEvent: { step: number } }): void;
  /** The held keys went out with a key. */
  onModifiersUsed(): void;
  /** What was copied has several lines, and the program in this terminal may run each one. */
  onUnsafePaste(): void;
};

/** The terminal itself, drawn by modules/terminal. Only for phones where src/terminal.ts says there is one. */
export const TerminalView: React.ComponentType<TerminalViewProps> =
  requireNativeView('TogleTerminal');
