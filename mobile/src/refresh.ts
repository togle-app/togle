import { AppState } from 'react-native';

export function isAppVisible(): boolean {
  const state = AppState.currentState;
  return state !== 'background' && state !== 'inactive';
}

/** Pause polling while the OS backgrounds the app, and reconcile immediately when it resumes. */
export function refreshWhileVisible(refresh: () => void, interval: number, initial = true) {
  let timer: ReturnType<typeof setInterval> | undefined;
  function resume(readNow: boolean) {
    if (timer !== undefined) return;
    timer = setInterval(refresh, interval);
    if (readNow) refresh();
  }
  function pause() {
    clearInterval(timer);
    timer = undefined;
  }
  if (isAppVisible()) resume(initial);
  const listener = AppState.addEventListener('change', state => {
    if (state === 'active') resume(true);
    else pause();
  });
  return () => {
    pause();
    listener?.remove();
  };
}
