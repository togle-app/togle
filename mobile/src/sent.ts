import type { PhoneActivity, PhoneQueue } from './phone-report';

/**
 * A message written on this phone, kept from the press on Send until the computer's own record of the conversation
 * shows it. It is on the screen at once, with a clock; the computer's answer turns the clock into a tick.
 */
export type SentMessage = {
  /** Goes to the computer with the words. The computer takes a message with one id only once, so trying again is safe. */
  id: string;
  text: string;
  at: number;
  /** The lines of yours the conversation held when this was sent: none of them is this message. */
  known: string[];
  /** On its way, taken by the computer, held in the agent's queue on the computer, or not taken. */
  phase: 'sending' | 'sent' | 'queued' | 'failed';
  error?: string;
};

export function activityKey(entry: PhoneActivity): string {
  return JSON.stringify([entry.kind, entry.id ?? entry.text]);
}

/** Words without spaces and line breaks: the computer's record may lay the same words out differently. */
const letters = (text: string) => text.replace(/\s+/g, '');

/** A queued message is shown cut to its first few hundred characters, with "…" after them. */
function queuedAs(shown: string, text: string) {
  const start = letters(shown.replace(/…$/, ''));
  return start.length > 0 && letters(text).startsWith(start);
}

/**
 * The sent messages that still need a card of their own: those that neither the conversation nor the agent's queue
 * shows yet. A message is told from an older one with the same words by the lines it knew when it was sent.
 */
export function unplaced(
  sent: SentMessage[],
  activity: PhoneActivity[],
  queue?: PhoneQueue,
): SentMessage[] {
  const yours = activity.filter(entry => entry.kind === 'you');
  const claimed = new Set<PhoneActivity>();
  const fresh = (message: SentMessage) => {
    const known = new Set(message.known);
    return yours.filter(
      entry => !claimed.has(entry) && !known.has(activityKey(entry)),
    );
  };
  const waiting: SentMessage[] = [];
  for (const message of sent) {
    const words = letters(message.text);
    const echo = fresh(message).find(entry => letters(entry.text) === words);
    if (echo) claimed.add(echo);
    else waiting.push(message);
  }
  return waiting.filter(message => {
    if (message.phase === 'failed' || message.phase === 'sending') return true;
    if (queue?.messages.some(shown => queuedAs(shown, message.text)))
      return false;
    // The computer said it took the message, so a new line of yours is it, even where the record words it
    // differently (the computer hides what looks like a password).
    const taken = message.phase === 'sent' && fresh(message)[0];
    if (taken) claimed.add(taken);
    return !taken;
  });
}
