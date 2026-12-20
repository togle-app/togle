const readline = require('node:readline')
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
