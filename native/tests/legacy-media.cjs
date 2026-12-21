const assert = require('node:assert/strict')
const {execFileSync} = require('node:child_process')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='
const temp = fs.realpathSync(os.tmpdir())
const root = fs.mkdtempSync(path.join(temp, 'togle-legacy-media-'))
const exporter = path.resolve(__dirname, '../tools/export-legacy-conversation.cjs')
const id = 'media-fixture'
const url = 'data:image/png;base64,' + png
const write = (name, text) => {
  const file = path.join(root, name)
  fs.writeFileSync(file, text, {flag: 'wx'})
  return file
}
const jsonl = rows => rows.map(row => JSON.stringify(row)).join('\n')
const run = (provider, source, tag, ...flags) => {
  const target = path.join(root, tag + '.json')
  const output = execFileSync(process.execPath, [exporter, provider, provider, source, target, ...flags], {encoding:'utf8'})
  return {copy: JSON.parse(fs.readFileSync(target, 'utf8')), output}
}

try {
  const past = write('codex.jsonl', jsonl([
    {type:'session_meta', payload:{id, cwd:root}},
    {type:'response_item', payload:{type:'message', id:'embedded', role:'user', content:[
      {type:'input_image', image_url:url}
    ]}},
    {type:'response_item', payload:{type:'message', id:'local', role:'user', content:[
      {type:'input_text', text:'Use the local screenshot'},
      {type:'local_image', path:'C:\\old-project\\screen.png'}
    ]}},
  ]))
  const assets = path.join(root, 'approved')
  fs.mkdirSync(assets)
  fs.writeFileSync(path.join(assets, 'screen.png'), Buffer.from(png, 'base64'))
  const state = write('copy.json', JSON.stringify({
    format:'togle-legacy-chat-window-1', source:{provider:'codex', profile:'codex', thread:id}, draft:'',
    unsent:[{text:'Preserve this receipt', receipt:'sending', images:[{name:'Pending.png', data:png}]}]
  }))
  const embedded = run('codex', past, 'embedded')
  assert.match(embedded.output, /1 recorded image was unavailable/)
  assert.equal(embedded.copy.message_images.local, undefined)
  assert.equal(embedded.copy.message_images.embedded[0].data, png)
  assert.equal(embedded.copy.messages[0].text, '')
  const {copy} = run('codex', past, 'both', '--window-copy', state, '--image-directory', assets)
  assert.equal(copy.source.thread, id)
  assert.equal(copy.format, 'togle-legacy-conversation-2')
  assert.deepEqual(copy.message_images.local, [{name:'screen.png', data:png}])
  assert.deepEqual(copy.pending_images['1'], [{name:'Pending.png', data:png}])
  assert.equal(copy.unsent[0].state, 'unconfirmed')

  const claude = write('claude.jsonl', jsonl([
    {isSidechain:true, sessionId:'other', type:'user', uuid:'branch', message:{content:'Private branch'}},
    {sessionId:id, cwd:root, type:'user', uuid:'claude-image', message:{content:[
      {type:'image', source:{type:'base64', media_type:'image/png', data:png}}
    ]}}
  ]))
  const claudeCopy = run('claude', claude, 'claude-copy').copy
  assert.deepEqual(claudeCopy.messages.map(row => row.id), ['claude-image'])
  assert.equal(claudeCopy.message_images['claude-image'][0].data, png)

  const hermes = write('hermes.json', JSON.stringify({id, cwd:root, messages:[
    {id:'hidden', active:0, role:'user', content:'Hidden'},
    {id:'hermes-image', role:'user', content:[{type:'image_url', image_url:{url}}]}
  ]}))
  const hermesCopy = run('hermes', hermes, 'hermes-copy').copy
  assert.deepEqual(hermesCopy.messages.map(row => row.id), ['hermes-image'])
  assert.equal(hermesCopy.message_images['hermes-image'][0].data, png)
  console.log('Claude, Codex and Hermes image exports preserve message IDs, local file consent and pending receipts.')
} finally {
  const resolved = fs.realpathSync(root)
  assert.equal(path.dirname(resolved), temp)
  assert(path.basename(resolved).startsWith('togle-legacy-media-'))
  fs.rmSync(resolved, {recursive: true, force: true})
}
