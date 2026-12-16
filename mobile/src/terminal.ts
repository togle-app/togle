import { requireOptionalNativeModule } from 'expo';

/** The native module in modules/terminal. An app from before it has none. */
type TerminalModule = {
  /** Whether the engine runs here: on every iPhone, and on a 64-bit phone with Android 10 or newer. Asking loads it. */
  available: boolean;
  /** Recorded terminals to try the view with. Only a build made to try it carries any. */
  recordings: string[];
  recording(name: string): Promise<string>;
};

const terminal = requireOptionalNativeModule<TerminalModule>('TogleTerminal');

// Asked in this order, a build without recordings starts without loading the engine.
export const recordedTerminals =
  terminal && terminal.recordings.length > 0 && terminal.available
    ? terminal
    : undefined;
