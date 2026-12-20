const readline = require('node:readline')
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const lines = readline.createInterface({input: process.stdin})
let folder
let turn
const rpc = value => process.stdout.write(JSON.stringify({jsonrpc: '2.0', ...value}) + '\n')
lines.on('line', line => {
  const request = JSON.parse(line)
  switch (request.method) {
    case 'initialize':
      rpc({id: request.id, result: {protocolVersion: 1, agentCapabilities: {}}})
      break
    case 'session/new':
      folder = request.params.cwd
      rpc({id: request.id, result: {sessionId: 'native-acp-fixture'}})
      break
    case 'session/prompt':
      if (turn !== undefined) throw new Error('The same ACP conversation got two active prompts')
      if (process.env.TOGLE_ACP_FIXTURE_PROFILE) {
        const prompt = request.params.prompt.map(part => part.text).join('\n')
        const query = prompt.split('\n').at(-1)
        if (prompt.startsWith('Prepare a concise agenda,')) {
          rpc({method: 'session/update', params: {sessionId: 'native-acp-fixture',
            update: {sessionUpdate: 'agent_message_chunk', content: {
              type: 'text', text: `Fixture agenda prepared by ${process.env.TOGLE_ACP_FIXTURE_PROFILE}.`,
            }}}})
          rpc({id: request.id, result: {stopReason: 'end_turn'}})
          break
        }
        if (query.startsWith('{') && query.includes('calendar.list')) {
          const check = JSON.parse(query)
          assert.equal(check.params.readOnly, true)
          const provider = process.env.TOGLE_ACP_FIXTURE_PROFILE
          const start = Date.parse(check.params.to) - 6 * 60 * 60 * 1000
          const events = Array.from({length: 24}, (_, index) => ({
            id: `${provider}-${index}`, title: `${provider} planning meeting ${index + 1} with cross-team review, agenda and open decisions for the next cycle`,
            start: new Date(start + index * 5 * 60 * 1000).toISOString(),
            end: new Date(start + (index + 1) * 5 * 60 * 1000).toISOString(),
          }))
          const partial = fs.existsSync(path.join(folder, `${provider}-partial-report`))
          const text = JSON.stringify({jsonrpc: '2.0', id: check.id,
            result: {calendarId: `${provider}-team-calendar`, complete: true, events}})
          for (const chunk of text.match(/.{1,1000}/g)) {
            rpc({method: 'session/update', params: {sessionId: 'native-acp-fixture',
              update: {sessionUpdate: 'agent_message_chunk', content: {type: 'text', text: chunk}}}})
          }
          fs.appendFileSync(path.join(folder, 'acp-service-runs.jsonl'), JSON.stringify({provider, id: check.id}) + '\n')
          rpc({id: request.id, result: {stopReason: partial ? 'max_tokens' : 'end_turn'}})
          break
        }
      }
      turn = request.id
      rpc({method: 'session/update', params: {sessionId: 'native-acp-fixture',
        update: {sessionUpdate: 'agent_message_chunk', content: {type: 'text', text: 'Fixture received the prompt.'}}}})
      rpc({id: 'fixture-permission', method: 'session/request_permission', params: {
        sessionId: 'native-acp-fixture',
        toolCall: {toolCallId: 'fixture-command', title: 'Fixture command',
          rawInput: {command: 'echo ACP fixture', cwd: folder}},
        options: [
          {optionId: 'allow', name: 'Allow once', kind: 'allow_once'},
          {optionId: 'deny', name: 'Deny', kind: 'reject_once'}
        ],
      }})
      break
    default:
      if (request.id === 'fixture-permission' && turn !== undefined) {
        const granted = request.result?.outcome?.optionId === 'allow'
        rpc({method: 'session/update', params: {sessionId: 'native-acp-fixture',
          update: {sessionUpdate: 'agent_message_chunk', content: {
            type: 'text', text: granted ? ' Approved once.' : ' Denied.',
          }}}})
        rpc({id: turn, result: {stopReason: 'end_turn'}})
        turn = undefined
      }
  }
})
