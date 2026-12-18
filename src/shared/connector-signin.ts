/** The public ChatGPT app directory only. OAuth callbacks, arbitrary MCP URLs,
 * link IDs, and free-form text from a server stay on the agent's own screen. */
const appPage = /^https:\/\/chatgpt\.com\/apps\/([a-z0-9][a-z0-9-]{0,63})\/([a-zA-Z0-9][a-zA-Z0-9_-]{0,95})\/?$/
const names = new Map([['github','GitHub'], ['gitlab','GitLab'], ['gmail','Gmail'], ['onedrive','OneDrive'], ['sharepoint','SharePoint']])

export function connectorSignIn(url: unknown) {
  if (typeof url !== 'string' || url.length > 200) return
  const match = appPage.exec(url)
  if (!match || match[0] !== url) return
  const app = match[1].split('-').filter(Boolean).map(word =>
    names.get(word) ?? word[0].toUpperCase() + word.slice(1)).join(' ')
  return { app, url, question: `Sign in to ${app} on ChatGPT to use it in Codex.` }
}

/** These decisions go to the outstanding request. Opening the browser alone
 * must never tell Codex that it may retry the tool. */
export const signInChoices = ['I’ve signed in', 'Skip'] as const

/** An isolated profile without a Codex screen can only dismiss an unsupported request. */
export const declineRequest = 'Decline request'
export function declineOnly(choices?: readonly string[]): boolean {
  return choices?.length === 1 && choices[0] === declineRequest
}

export function validSignInRequest(request: Record<string,unknown>): boolean {
  if (request.appSignIn === undefined) return true
  const app = connectorSignIn(request.appSignIn)
  return !!app && request.kind === 'question' && request.approval === undefined &&
    request.question === app.question && Array.isArray(request.choices) &&
    request.choices.length === signInChoices.length && signInChoices.every((choice,i) => (request.choices as unknown[])[i] === choice)
}
