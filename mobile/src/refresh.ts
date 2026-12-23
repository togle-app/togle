import { AppState } from 'react-native';
import { startRefreshTimer } from '../../src/shared/reach-time';

export function isAppVisible(): boolean {
  const state = AppState.currentState;
  return state !== 'background' && state !== 'inactive';
}

/** Pause polling while the OS backgrounds the app, and reconcile immediately when it resumes. */
export function refreshWhileVisible(refresh: (scheduled?: true) => void, interval: number, initial = true, hidden?: () => void) {
  let timer: ReturnType<typeof startRefreshTimer> | undefined;
  let stopped = false;
  function resume(readNow: boolean) {
    if (stopped || timer) return;
    timer = startRefreshTimer(() => refresh(true), interval);
    if (readNow) refresh();
  }
  function pause() {
    timer?.stop();
    timer = undefined;
    hidden?.();
  }
  if (isAppVisible()) resume(initial);
  const listener = AppState.addEventListener('change', state => {
    // An already queued foreground callback can arrive after the view closed.
    if (stopped) return;
    if (state === 'active') resume(true);
    else pause();
  });
  return {
    reset: () => timer?.reset(),
    stop: () => {
      stopped = true;
      pause();
      listener?.remove();
    },
  };
}
