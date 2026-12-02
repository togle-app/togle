import { generateKeyPairSync, verify } from 'node:crypto';
import { signRelayText } from '../../src/shared/cloudflare-client';

jest.mock('node:crypto', () => {
  const crypto = jest.requireActual('node:crypto');
  return { ...crypto, sign: (...args) => Uint8Array.from(crypto.sign(...args)) };
});

test('relay proofs from native Uint8Array signatures are encoded as base64url', () => {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const signKey = privateKey.export({ type: 'pkcs8', format: 'der' }).toString('base64url');
  const text = 'invitation proof fixture';
  const proof = signRelayText({ signKey }, text);
  expect(proof).toMatch(/^[A-Za-z0-9_-]{86}$/);
  expect(verify(null, Buffer.from(text), publicKey, Buffer.from(proof, 'base64url'))).toBe(true);
});
