// The receiving phone keeps a one-time private key in memory. Only the public
// request and encrypted response may be copied to the system clipboard.
import { gcm } from '@noble/ciphers/aes.js';
import { sha256 } from '@noble/hashes/sha2.js';
import { randomBytes } from '@noble/hashes/utils.js';
import { ml_kem768 } from '@noble/post-quantum/ml-kem.js';
import { Buffer } from 'buffer';

type Service = { channel: string; accountUrl: string; relay: string };
type Item = { id: string; title: string; done: boolean; session?: string };

const lifetime = 10 * 60 * 1000;
const base64 = (bytes: Uint8Array) => Buffer.from(bytes).toString('base64');

export function taskRequest(text: string, service: Service, user: string) {
  if (!user || !service.channel || !service.accountUrl || !service.relay || text.length > 1800) return;
  const parts = text.split(':');
  if (parts.length !== 5 || parts[0] !== 'togle-task-request' || parts[1] !== 'v1') return;
  const [, , until, encoded, tag] = parts;
  const remaining = Number(until) - Date.now();
  if (!/^\d{13}$/.test(until) || remaining <= 0 || remaining > lifetime) return;
  const key = new Uint8Array(Buffer.from(encoded, 'base64'));
  if (key.length !== 1184 || base64(key) !== encoded) return;
  const scope = 'native-' + service.channel + '|' + service.accountUrl.replace(/\/+$/, '') + '|' + service.relay;
  const input = parts.slice(0, 4).join(':') + '\0' + scope + '\0' + user;
  if (Buffer.from(sha256(Buffer.from(input))).toString('hex') !== tag) return;
  return {
    code: (tag.slice(0, 4) + ' ' + tag.slice(4, 8)).toUpperCase(),
    encrypt(items: readonly Item[]) {
      if (Date.now() >= Number(until) || !items.length || items.length > 1500) return;
      // Keep this allow-list independent of any future fields on local records.
      const tasks = items.map(({id, title, done, session}) => ({id, title, done, session}));
      const plain = Buffer.from(JSON.stringify(tasks));
      try {
        if (plain.length > 128 * 1024) return;
        const nonce = randomBytes(12);
        const { cipherText, sharedSecret } = ml_kem768.encapsulate(key);
        try {
          const sealed = gcm(sharedSecret, nonce, Buffer.from(text)).encrypt(plain);
          return ['togle-tasks', 'v1', base64(cipherText), base64(nonce), base64(sealed)].join(':');
        } finally {
          sharedSecret.fill(0);
        }
      } finally {
        plain.fill(0);
      }
    },
  };
}
