import { hideSecrets } from '../device-core/redaction';
import { replyWords } from '../../src/shared/quote';
import { checkTerminal, confirmedAfter } from '../../src/shared/chat-delivery';
import type { PhoneActivity, PhoneQueue } from './phone-report';

/**
 * A message written on this phone, kept from the press on Send until the computer's own record of the conversation
 * shows it. It is on the screen at once, with a clock; the computer's answer turns the clock into a tick.
 */
export type SentMessage = {
  /** Retries use this id and the original timestamp so the host can return its saved receipt. */
  id: string;
  text: string;
  quote?: string;
  at: number;
  /** The lines of yours the conversation held when this was sent: none of them is this message. */
  known: string[];
  /** Matching queued messages already visible when the draft was sent. */
  knownQueued?: number;
  /** In flight, acknowledged, held in the host queue, or awaiting confirmation after an error. */
  phase: 'sending' | 'sent' | 'queued' | 'failed';
  error?: string;
};

export function activityKey(entry: PhoneActivity): string {
  return JSON.stringify([entry.kind, entry.id ?? entry.text]);
}

// Reports redact credentials and may normalize whitespace before displaying the message.
const wordsOf = (text: string) => text.trim().replace(/\s+/g, ' ');
const reportedWords = (text: string) => wordsOf(hideSecrets(text));

// Use the same projection the host puts on the wire for a queue row.
const queueWords = (text: string) =>
  wordsOf(text.length > 320 ? text.slice(0, 319) + '…' : text);

export function matchingQueueCount(text: string, queue?: PhoneQueue) {
  const words = queueWords(hideSecrets(text.trim()));
  return queue?.messages.filter(shown => reportedWords(shown) === words).length ?? 0;
}

/** Remove each optimistic card only when a distinct new host line or queue slot accounts for it. */
export function unplaced(
  sent: SentMessage[],
  activity: PhoneActivity[],
  queue?: PhoneQueue,
): SentMessage[] {
  if (!sent.length) return sent;
  const yours = activity.filter(entry => entry.kind === 'you')
    .map(entry => ({ entry, key: activityKey(entry), words: reportedWords(entry.text) }));
  const queued = queue?.messages.map(reportedWords);
  const claimed = new Map<string, string>();
  const queueSlots = new Set<number>();
  const waiting = sent.filter(message => {
    const redacted = hideSecrets(replyWords(message).trim());
    const words = wordsOf(redacted);
    const echo = yours.find(row => !claimed.has(row.key) && !message.known.includes(row.key) && row.words === words &&
      (!checkTerminal(message.error) || confirmedAfter(row.entry, message.at)));
    if (echo) {
      claimed.set(echo.key, words);
      return false;
    }
    if (message.phase !== 'queued' || !queued) return true;
    let matching = 0;
    const expected = queueWords(redacted);
    const slot = queued.findIndex((shown, index) => {
      if (shown !== expected) return false;
      return ++matching > (message.knownQueued ?? 0) && !queueSlots.has(index);
    });
    if (slot === -1) return true;
    queueSlots.add(slot);
    return false;
  });
  if (waiting.length === sent.length) return sent;
  // The matched cards leave state. Their echoes must stay claimed on subsequent renders,
  // even when two identical messages were sent before the first acknowledgment arrived.
  return waiting.map(message => {
    const redacted = hideSecrets(replyWords(message).trim());
    const words = wordsOf(redacted);
    const known = [...message.known];
    for (const [key, claimedWords] of claimed)
      if (words === claimedWords && !known.includes(key)) known.push(key);
    let matches = 0;
    let knownQueued = message.knownQueued ?? 0;
    const expected = queueWords(redacted);
    queued?.forEach((shown, index) => {
      if (shown !== expected) return;
      matches++;
      if (queueSlots.has(index)) knownQueued = Math.max(knownQueued, matches);
    });
    return known.length === message.known.length && knownQueued === (message.knownQueued ?? 0)
      ? message
      : { ...message, known, knownQueued };
  });
}
