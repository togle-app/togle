const HIDDEN = '••••'

// Shapes of secrets: keys with a known prefix, tokens in the open, private key blocks, and values after words like
// password, secret, token or key.
const SECRETS: RegExp[] = [
  /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----|$)/g,
  /\b(sk|pk|rk)[-_](live|test|proj|ant|or)?[-_]?[A-Za-z0-9_-]{16,}/g,
  /\b(ghp|gho|ghu|ghs|ghr|github_pat|glpat|xox[abprs]|hf|npm|pypi|sk_live|rk_live|AIza)[-_A-Za-z0-9]{16,}/g,
  /\bAKIA[0-9A-Z]{16}\b/g,
  /\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}/g,
  /\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{16,}/gi,
  /\b(pass(word)?|passwd|pwd|secret|token|api[-_]?key|access[-_]?key|private[-_]?key|client[-_]?secret)(\s*[:=]\s*|\s+)("[^"\s]{4,}"|'[^'\s]{4,}'|[^\s"',;]{4,})/gi,
  /\b[A-Za-z][A-Za-z0-9+.-]*:\/\/[^\s/:@]+:[^\s/@]+@/g
]

/** The text with whatever looks like a key or a password hidden. */
export function hideSecrets(text: string): string {
  let shown = text
  for (const pattern of SECRETS) {
    shown = shown.replace(pattern, (match, ...groups: unknown[]) => {
      // For "password: value" keep the word and hide the value; for a URL with a password, keep the scheme and the user.
      if (/^(pass|passwd|pwd|secret|token|api|access|private|client)/i.test(match)) {
        const word = String(groups[0] ?? '')
        const between = match.slice(word.length).match(/^(\s*[:=]\s*|\s+)/)?.[0] ?? ' '
        return `${match.slice(0, word.length)}${between}${HIDDEN}`
      }
      if (/^[A-Za-z][A-Za-z0-9+.-]*:\/\//.test(match)) return match.replace(/:[^:@/]+@$/, `:${HIDDEN}@`)
      return HIDDEN
    })
  }
  return shown
}
