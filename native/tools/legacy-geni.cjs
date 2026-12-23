// Keep this projection apart from the encrypted file so tests never open private data.
const { createHash } = require('node:crypto')

const requireCondition = (ok, message) => {
  if (!ok) throw new Error(message)
}
const text = value => typeof value === 'string' && value.trim().length > 0
const incomplete = 'The earlier Ask Geni conversation is incomplete or unsupported.'

function project(saved, owner) {
  requireCondition(saved?.format === 1 && /^[a-f0-9]{32}$/.test(owner), incomplete)
  const messages = saved.chats?.[owner + '/agents']
  requireCondition(Array.isArray(messages) && messages.length,
    'No conversation matched this exact sign-in. Check the earlier subscription and the selected Codex profile.')
  requireCondition(messages.length <= 60, incomplete)
  const turns = []
  const ids = new Set()
  // The earlier retention policy can leave the first answer without its
  // question. Never attach it to an unrelated message or another thread.
  const offset = messages[0]?.role === 'assistant' ? 1 : 0
  for (let index = offset; index < messages.length; index += 2) {
    const question = messages[index]
    const answer = messages[index + 1]
    requireCondition(question?.role === 'user' && answer?.role === 'assistant' &&
      text(question.id) && text(answer.id) && text(question.text) && text(answer.text) &&
      Number.isSafeInteger(question.at) && question.at > 0 &&
      !question.meetingScope && !answer.meetingScope && !question.phase && !answer.phase, incomplete)
    const id = createHash('sha256').update(JSON.stringify(['previous-geni-turn', owner, question.id, answer.id]))
      .digest('hex').slice(0, 32)
    requireCondition(!ids.has(id), incomplete)
    ids.add(id)
    // No proposals, navigation, quick replies, schedules, evidence or work
    // objects cross into the new app. Saved text is never submitted as input.
    const model = answer.work?.model
    turns.push({id, at: question.at, question: question.text, answer: answer.text, model: text(model) ? model : null})
  }
  requireCondition(turns.length > 0 && Buffer.byteLength(JSON.stringify(turns)) <= 1_490_000, incomplete)
  return {owner, turns}
}

async function transfer({source, review, request, read}) {
  requireCondition(source === 'chatgpt-default' || /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(source),
    'Choose the original ChatGPT subscription ID.')
  requireCondition(review === undefined || /^[a-f0-9]{64}$/.test(review), 'Pass the review code from the preview.')
  const match = request({source})
  if (match.status === 'already_imported') return {status:'already_imported'}
  requireCondition(match.status === 'match' && /^[a-f0-9]{32}$/.test(match.owner),
    'Could not verify this subscription.')
  const copy = project(await read(), match.owner)
  const report = request({source, copy, review})
  // Never print arbitrary data from the source store or the child process.
  if (report.status === 'already_imported') return {status:'already_imported'}
  if (review === undefined) {
    const {add, keep, omitted, review:code} = report
    requireCondition(report.status === 'preview' && /^[a-f0-9]{64}$/.test(code) &&
      [add, keep, omitted].every(n => Number.isInteger(n) && n >= 0 && n <= 30) &&
      add + omitted === copy.turns.length && add + keep <= 30, 'Could not review the import.')
    return {status:'preview', add, keep, omitted, review:code}
  }
  requireCondition(report.status === 'imported' && Number.isInteger(report.added) && report.added > 0 &&
    report.added <= copy.turns.length, 'The import changed. Preview it again.')
  return {status:'imported', added:report.added}
}

// The separate Windows reader has no account and no access to Geni actions.
// Only a plain, manual page link can accompany a historical answer.
function page(ui) {
  if (!ui || typeof ui !== 'object' || Array.isArray(ui) || Object.keys(ui).length !== 2 ||
      !Object.hasOwn(ui, 'action') || !Object.hasOwn(ui, 'screen') || ui.action !== 'open') return null
  return ['inbox', 'meetings', 'tasks', 'agents'].includes(ui.screen) ? ui.screen : null
}

async function archive({review, request, read}) {
  requireCondition(review === undefined || /^[a-f0-9]{64}$/.test(review), 'Pass the review code from the preview.')
  const saved = await read()
  const names = Object.keys(saved?.chats ?? {}).filter(name => name.endsWith('/agents'))
  requireCondition(names.length === 1 && /^[a-f0-9]{32}\/agents$/.test(names[0]),
    'A local copy needs exactly one ordinary Ask Geni conversation.')
  const key = names[0]
  const rows = saved.chats[key]
  const copy = project(saved, key.slice(0, 32))
  const offset = rows.length - 2 * copy.turns.length
  const turns = copy.turns.map((entry, index) => [entry, page(rows[offset + index * 2 + 1].ui)])
  const source = createHash('sha256').update(JSON.stringify([key, rows])).digest('hex')
  const result = request({source, turns, review})
  const {status, count, links} = result
  requireCondition(count === turns.length && links === turns.filter(([,screen]) => screen).length,
    'The local copy did not match the reviewed conversation.')
  if (status === 'already_archived') return {status, count, links}
  if (review === undefined) {
    requireCondition(status === 'preview' && /^[a-f0-9]{64}$/.test(result.review), 'Could not review the local copy.')
    return {status, count, links, review:result.review}
  }
  requireCondition(status === 'archived', 'Preview the local copy again.')
  return {status, count, links}
}

module.exports = { project, transfer, archive }
