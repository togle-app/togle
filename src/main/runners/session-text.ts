import os from 'node:os'
import { redactCredentialFormats } from '@shared/secret-redaction'

const normalizeLine = (text: string): string => text.replace(/\s+/g, ' ').trim()
export const compactLine = (text: string, max = 90): string => normalizeLine(text).slice(0, max)

export const oneLine = (text: string, max: number): string => {
  const line = normalizeLine(text)
  return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line
}

/** The most of what was asked first that Togle's sorting reads with a task's name. */
const ASKED_CHARS = 300
/** The line Togle adds after the words a task is given with a call (TaskBox.tsx, call-agents.ts): where the call is saved, not what was asked. */
const CALL_LINE = /\s*A call is saved at [\s\S]*$/
/** A path in the person's home folder, written from ~: the folder's name is their user name. */
function withoutHome(text: string): string {
  const home = os.homedir().replace(/[\\/]+$/, '')
  if (!home) return text
  const pattern = home.split(/[\\/]+/).map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('[\\\\/]+')
  return text.replace(new RegExp(pattern, process.platform === 'win32' ? 'gi' : 'g'), '~')
}
/**
 * What was asked first in a task, as Togle's sorting reads it: the person's words (without Togle's line about a saved call),
 * in one line with no secret in it and the home folder written as ~, at most 300 characters. None when it says no more than
 * the task's name (a task named by its first words).
 */
export function askedLine(text: string, title: string): string | undefined {
  const asked = oneLine(withoutHome(withoutSecrets(text.slice(0, 4000).replace(CALL_LINE, ''))), ASKED_CHARS)
  const plain = (line: string): string => normalizeLine(line.replace(/…$/, '')).toLowerCase()
  if (!asked || plain(title).startsWith(plain(asked)) || (plain(asked).startsWith(plain(title)) && asked.length <= title.length + 8)) return undefined
  return asked
}

// ---- Keys, passwords and tokens ----

const REMOVED = '[secret removed]'

/**
 * Whether what's written after "password:" or "TOKEN=" looks made up to be secret (a password, a key), not a word, a
 * number, a path, or code that reads it from somewhere ("req.headers.authorization", "process.env.API_KEY").
 */
function secretLike(value: string): boolean {
  if (value.startsWith('[secret')) return false
  if (/^(?:process\.env|os\.environ|env\b|config\b|settings\b|secrets?\.|self\.|this\.|req\.|request\.|getenv|ENV\[|\$|%\w+%|<|\{)/i.test(value)) return false
  // A name in code (a.b.c), a call, a path.
  if (/^[A-Za-z_]\w*(?:\.[A-Za-z_]\w*)+;?$/.test(value) || value.includes('(') || /^(?:[A-Za-z]:[\\/]|\/|~\/|\.\.?[\\/])/.test(value)) return false
  // Letters and digits together (hunter2, a key), or a long run of both cases (a key without digits).
  return (/\d/.test(value) && /[A-Za-z]/.test(value)) || (value.length >= 16 && /[a-z]/.test(value) && /[A-Z]/.test(value) && !/['’]/.test(value))
}
const unlessPlain = (keep: string) => (match: string, lead: string, value: string): string => (secretLike(value) ? `${lead}${keep}` : match)

const DESCRIBED_CREDENTIALS: [RegExp, string | ((...m: string[]) => string)][] = [
  // A password in quotes, spaces and all; and one said in words ("the password is …").
  [/(\b(?:password|passwd|passphrase)["']?\s{0,3}[:=]\s{0,3})(["'])[^"'\n]{4,200}\2/gi, `$1$2${REMOVED}$2`],
  [/(\b(?:password|passcode|passphrase)\s+(?:is|was)\s+["']?)([^\s"',;]{4,100})/gi, unlessPlain(REMOVED)],
  // A setting of theirs by its name: DB_PASS=…, SECRET_KEY_BASE=…, SMTP_PASSWORD="…".
  [/(\b[A-Z][A-Z0-9_]*(?:PASS|SECRET|TOKEN|KEY|CREDENTIALS?)[A-Z0-9_]*\s{0,3}=\s{0,3}["']?)([^\s"'`]{4,200})/g, unlessPlain(REMOVED)],
  [
    /((?:api[_-]?key|apikey|secret(?:[_-]?key)?|access[_-]?key|client[_-]?secret|auth[_-]?token|access[_-]?token|refresh[_-]?token|token|password|passwd|pwd)["']?\s{0,3}[:=]\s{0,3}["']?)([^\s"'`,;)}\]]{6,200})/gi,
    unlessPlain(REMOVED)
  ]
]

/** A text with the keys, tokens and passwords in it taken out. */
export function withoutSecrets(text: string): string {
  let out = redactCredentialFormats(text, REMOVED, { keepAuthScheme: true })
  for (const [pattern, put] of DESCRIBED_CREDENTIALS) out = typeof put === 'string' ? out.replace(pattern, put) : out.replace(pattern, put)
  return out
}
