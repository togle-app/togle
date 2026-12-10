/** Calls `wake` when the app returns to the foreground or the network changes to a usable one. Returns how to stop watching. */
export function watchConnection(wake: (reason: 'foreground' | 'network') => void): () => void
