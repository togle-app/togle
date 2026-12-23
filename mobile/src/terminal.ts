import { requireOptionalNativeModule } from 'expo';

/** The native module in modules/terminal. An app from before it has none. */
type TerminalModule = {
  /** Whether the native engine loads on this device and CPU. */
  available: boolean;
  /** Earlier runtime 3 builds have the view but no native single-tap event. */
  tapToType?: boolean;
  /** Recorded terminals to try the view with. Only a build made to try it carries any. */
  recordings: string[];
  recording(name: string): Promise<string>;
};

const terminal = requireOptionalNativeModule<TerminalModule>('TogleTerminal');

/** Whether this phone can show a terminal. Ask only when there is one to show, because asking loads the engine. */
export const canShowTerminals = () => terminal?.available === true;
export const needsLegacyTap = !!terminal && !terminal.tapToType;

// Asked in this order, a build without recordings starts without loading the engine.
export const recordedTerminals =
  terminal && terminal.recordings.length > 0 && terminal.available
    ? terminal
    : undefined;
