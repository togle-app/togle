const HIDDEN = '••••'

const SECRET_FORMATS = [
  /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----|$)/g,
  /\b(sk|pk|rk)[-_](live|test|proj|ant|or)?[-_]?[A-Za-z0-9_-]{16,}/g,
  /\b(ghp|gho|ghu|ghs|ghr|github_pat|glpat|xox[abprs]|hf|npm|pypi|sk_live|rk_live|AIza)[-_A-Za-z0-9]{16,}/g,
  /\bAKIA[0-9A-Z]{16}\b/g,
  /\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g,
  /\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{16,}/gi
]

const CREDENTIAL_NAME = 'password|passwd|pwd|secret|token|(?:api|access|private|signing)[-_]?key|client[-_]?secret|service[-_]?role[-_]?key'
const QUOTED_VALUE = String.raw`"(?:[^"\\\x60]|[\\\x60][\s\S])*"|'(?:[^'\\]|\\[\s\S])*'`
// Shell assignments can join quoted and unquoted parts without a space.
const ASSIGNED_VALUE = String.raw`(?:${QUOTED_VALUE}|\\[^\r\n]|[^\s"',;\\\x60])+|["'][^\r\n]*`
const ASSIGNMENT = new RegExp(String.raw`(\b(?:[a-z0-9_]+_)?(?:${CREDENTIAL_NAME}|pass)[ \t]*=[ \t]*)(${ASSIGNED_VALUE})`, 'gi')
const VALUE = String.raw`${QUOTED_VALUE}|[^\s"',;]{4,}`
const EXPLICIT_VALUE = new RegExp(String.raw`(\b(?:${CREDENTIAL_NAME}|pass)[ \t]*:[ \t]*|--(?:[a-z0-9]+[-_])*(?:${CREDENTIAL_NAME}|pass)[ \t]+)(${VALUE})`, 'gi')
const AFTER_CREDENTIAL = String.raw`(\b(?:${CREDENTIAL_NAME})[ \t]+)`
// In prose, a credential name followed by a space needs evidence of a value, such as quotes or a generated identifier.
const OPAQUE_VALUE = String.raw`(?=[A-Za-z0-9._~+/=-]*[0-9])[A-Za-z0-9._~+/=-]{16,}(?![A-Za-z0-9._~+/=-])`
const IMPLICIT_VALUE = new RegExp(String.raw`${AFTER_CREDENTIAL}(${QUOTED_VALUE}|${OPAQUE_VALUE})`, 'gi')
const COMMAND_VALUE = new RegExp(String.raw`${AFTER_CREDENTIAL}(${VALUE})`, 'gi')
const JSON_CREDENTIAL = new RegExp(String.raw`("(?:[a-z0-9_-]+[_-])?(?:${CREDENTIAL_NAME}|(?:access|auth|refresh|id)[-_]?token|pass|authorization|cookie)"\s*:\s*)("(?:[^"\\]|\\.)*")`, 'gi')
const URL_PASSWORD = /(\b[A-Za-z][A-Za-z0-9+.-]*:\/\/[^\s/:@]+:)[^\s/@]+@/g

const hideValue = (match: string, label: string, value: string): string =>
  value === '""' || value === "''" ? match : label + HIDDEN

/** Hide recognized credentials in text shared with other devices. */
export function hideSecrets(text: string): string {
  for (const format of SECRET_FORMATS) text = text.replace(format, HIDDEN)
  return text.replace(ASSIGNMENT, hideValue).replace(EXPLICIT_VALUE, hideValue).replace(JSON_CREDENTIAL, hideValue)
    .replace(IMPLICIT_VALUE, hideValue)
    .replace(URL_PASSWORD, (_match, address: string) => address + HIDDEN + '@')
}

/** Commands may pass a credential as a positional argument. */
export function hideCommandSecrets(command: string): string {
  return hideSecrets(command).replace(COMMAND_VALUE, hideValue)
}
