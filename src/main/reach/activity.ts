import { isDeviceId } from '@shared/courier-protocol'
import type { ActedHere } from '@shared/reach'
import { hideCommandSecrets } from '@shared/secret-redaction'

export const ACTIVITY_LIMIT = 50

function oneLine(value: string, limit: number, fallback: string): string {
  // Never cut a credential off from its label before masking it. The same text can
  // appear in system notifications, where a second line could impersonate a prompt.
  if (value.length > 16_384) return fallback
  const line = hideCommandSecrets(value).replace(/[\p{Cc}\p{Bidi_Control}\u2028\u2029]+/gu, ' ').trim()
  const safe = hideCommandSecrets(line)
  return safe.length > limit ? safe.slice(0, limit - 1).replace(/[\uD800-\uDBFF]$/, '') + '…' : safe || fallback
}

/** Use one record for storage, Settings and notifications. Do not forward extra fields from old files. */
export function safeActivity({ at, device, name, what }: ActedHere): ActedHere {
  return { at, device, name: oneLine(name, 100, 'Device'), what: oneLine(what, 320, 'Remote action') }
}

export function readActivity(value: unknown): ActedHere[] {
  if (!Array.isArray(value)) return []
  return value.slice(0, ACTIVITY_LIMIT).flatMap(item =>
    item && isDeviceId(item.device) && Number.isSafeInteger(item.at) && item.at > 0 && item.at <= 8.64e15 &&
    typeof item.name === 'string' && typeof item.what === 'string' ? [safeActivity(item)] : [])
}
