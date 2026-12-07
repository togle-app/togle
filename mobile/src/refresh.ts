import { AppState } from 'react-native';
import { startRefreshTimer } from '../../src/shared/reach-time';

export function isAppVisible(): boolean {
  const state = AppState.currentState;
  return state !== 'background' && state !== 'inactive';
}

/** Pause polling while the OS backgrounds the app, and reconcile immediately when it resumes. */
export function refreshWhileVisible(refresh: (scheduled?: true) => void, interval: number, initial = true, hidden?: () => void) {
  let timer: ReturnType<typeof startRefreshTimer> | undefined;
  function resume(readNow: boolean) {
    if (timer) return;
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
    if (state === 'active') resume(true);
    else pause();
  });
  return {
    reset: () => timer?.reset(),
    stop: () => {
      pause();
      listener?.remove();
    },
  };
}
