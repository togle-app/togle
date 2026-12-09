import os from 'node:os'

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

// Each takes time in proportion to the text's length (no pattern can backtrack over it).
const SECRETS: [RegExp, string | ((...m: string[]) => string)][] = [
  // A private key (PGP's too), or one cut off before its end line.
  [
    /-----BEGIN [A-Z ]{0,30}PRIVATE KEY(?: BLOCK)?-----(?:[\s\S]{0,10000}?-----END [A-Z ]{0,30}PRIVATE KEY(?: BLOCK)?-----|[A-Za-z0-9+/=\s]{0,10000})/g,
    REMOVED
  ],
  [/\b(?:sk|rk)_(?:live|test)_[0-9A-Za-z]{16,}/g, REMOVED],
  [/\bsk-(?:ant-|proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}/g, REMOVED],
  [/\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,}|glpat-[A-Za-z0-9_-]{20,})/g, REMOVED],
  [/\bxox[abposr]-[A-Za-z0-9-]{10,}/g, REMOVED],
  [/\b(?:AKIA|ASIA)[0-9A-Z]{16}\b/g, REMOVED],
  [/\bAIza[0-9A-Za-z_-]{35}/g, REMOVED],
  [/\bnpm_[A-Za-z0-9]{36}/g, REMOVED],
  [/\bwhsec_[A-Za-z0-9+/=]{20,}/g, REMOVED],
  [/\bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}/g, REMOVED],
  [/\bGOCSPX-[A-Za-z0-9_-]{20,}/g, REMOVED],
  [/\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g, REMOVED],
  // Webhooks, whose address is the key.
  [/\b(https:\/\/hooks\.slack\.com\/services\/)[A-Za-z0-9/_-]{20,}/g, `$1${REMOVED}`],
  [/\b(https:\/\/(?:discord|discordapp)\.com\/api\/webhooks\/\d+\/)[A-Za-z0-9_-]{20,}/g, `$1${REMOVED}`],
  [/\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{20,}/gi, `$1 ${REMOVED}`],
  // An address with its password in it: a database's (postgresql+psycopg2://app:…@, redis://:…@), a registry's.
  [/\b([a-z][a-z0-9+.-]{1,30}:\/\/[^:\s/@]{0,100}:)[^@\s/]{1,200}@/gi, `$1${REMOVED}@`],
  // A connection string's key (Azure's AccountKey=…;), and passwords given to commands.
  [/\b((?:Account|SharedAccess)Key=)[^;\s"']{10,200}/g, `$1${REMOVED}`],
  [/(\bcurl\b[^\n]{0,200}?\s(?:-u|--user)\s+[^:\s]{1,100}:)\S{1,200}/g, `$1${REMOVED}`],
  [/(\bmysql(?:dump|admin)?\b[^\n]{0,200}?\s-p)[^\s-]\S{0,200}/g, `$1${REMOVED}`],
  [/(\bdocker\s+login\b[^\n]{0,200}?\s(?:-p|--password)[\s=]+)\S{1,200}/g, `$1${REMOVED}`],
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
  let out = text
  for (const [pattern, put] of SECRETS) out = typeof put === 'string' ? out.replace(pattern, put) : out.replace(pattern, put as (...m: string[]) => string)
  return out
}
