// Use the current watched build with a private data directory and socket.
// The real server, its projects and its existing device grants stay untouched.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import net from 'node:net'
import { setTimeout as delay } from 'node:timers/promises'

import { checkServerGoal } from './server-goals.mjs'
import { verifyServerGroup, vpsGroupWorkspace } from './paired-group-server.mjs'

const serverName = 'Fixture VPS'
const profileName = 'Server review'

// The arguments name the disposable worker only. No private value is
// printed, used as a shell argument or interpolated into the SSH command.
async function enrollment(alias,root,email,operation) {
  assert.match(root,/^\/tmp\/togle-native-reach-[0-9a-f-]{36}$/)
  const child=spawn('ssh',['-T','-o','BatchMode=yes','-o','StrictHostKeyChecking=yes','-o','ForwardAgent=no',
    '-o','ConnectTimeout=15',alias,root+'/cli '+root+'/host.sock dev-vps-setup'],
    {windowsHide:true,stdio:['pipe','pipe','ignore'],timeout:50_000})
  child.stdin.on('error',()=>{})
  let out=''
  child.stdout.on('data',data=>{if (out.length<=1024) out+=data.toString()})
  const end=new Promise(resolve=>{child.once('error',()=>resolve(-1)); child.once('close',resolve)})
  child.stdin.end(JSON.stringify({email,operation}))
  assert.equal(await end,0,'the private VPS helper completed')
  assert(out.length<=1024)
  if (operation.step==='assistant' && out.startsWith('{')) {
    const review=JSON.parse(out)
    assert.deepEqual(Object.keys(review).sort(),['access','connection','profiles','review'])
    assert.match(review.review,/^[0-9a-f]{32}$/)
    assert(!out.includes('profile-1')&&!out.includes('auth.json'))
    return review
  }
  if (operation.step==='share' && out.startsWith('{')) {
    const review=JSON.parse(out)
    assert.deepEqual(Object.keys(review).sort(),['allow','automation','project','review'])
    assert.match(review.review,/^[0-9a-f]{32}$/)
    assert.equal(review.project,'shared')
    assert.equal(review.automation,true)
    assert(Array.isArray(review.allow))
    return review
  }
  assert(/^"[a-z_]+"\s*$/.test(out) && out.length<=96,'only an enrollment status may leave the VPS')
  return JSON.parse(out)
}

async function onTestServer({alias, settings, until, ipc, groupModel, app, goalModel}, check) {
  assert(/^[a-zA-Z][a-zA-Z0-9.-]{0,63}$/.test(alias))
  assert.equal(settings.accountUrl,'http://127.0.0.1:55431')
  assert.equal(settings.relay,'ws://127.0.0.1:18787/v1')
  assert.match(settings.key,/^[a-zA-Z0-9_.-]+$/)
  const root = '/tmp/togle-native-reach-' + randomUUID()
  const program = groupModel ? await readFile(groupModel) :
    (await readFile(new URL('./server-codex.py', import.meta.url), 'utf8')).replaceAll('\r\n','\n')
  if(groupModel) assert.equal(program.subarray(0,4).toString('hex'),'7f454c46','Expected the local Linux goal fixture')
  const shared=root+(groupModel?'/togle-reach-fixture-v':'')+'/shared'
  const contents=groupModel?vpsGroupWorkspace(shared,root+'/private'):null
  const port = await new Promise((resolve, reject) => {
    const probe = net.createServer().once('error',reject).listen(0,'127.0.0.1', () => {
      const {port} = probe.address()
      probe.close(error => error ? reject(error) : resolve(port))
    })
  })
  const child = spawn('ssh',['-T','-o','BatchMode=yes','-o','ConnectTimeout=15','-o','ExitOnForwardFailure=yes',
    '-L','127.0.0.1:' + port + ':' + root + '/host.sock',alias,'python3 -u -'],
  {windowsHide:true,stdio:['pipe','pipe','pipe']})
  let output = ''
  child.stdout.on('data',data => {output += data.toString()})
  child.stderr.resume()
  child.stdin.on('error',() => {})
  const finished = new Promise(resolve => {
    child.once('exit',resolve)
    child.once('error',() => resolve(-1))
  })
  child.stdin.end(`import base64, os, pathlib, re, shutil, subprocess, time
base = pathlib.Path(os.environ.get("XDG_DATA_HOME", pathlib.Path.home() / ".local/share")) / "togle-native-dev-workflow"
revision = (base / "current").read_text().strip()
assert re.fullmatch("[a-f0-9]{64}", revision)
version = base / "versions" / revision
root = pathlib.Path("${root}")
assert root.parent == pathlib.Path("/tmp") and re.fullmatch("togle-native-reach-[0-9a-f-]{36}", root.name)
root.mkdir(mode=0o700)
identity = root.stat()
process = None
try:
    data = root
    if ${groupModel?'True':'False'}:
        data = root / "togle-reach-fixture-v"
        data.mkdir(mode=0o700)
        (root / "private").mkdir()
        (data / "allow-goal-fixture").write_text("local-only")
        (data / "workspace.json").write_bytes(base64.b64decode("${Buffer.from(JSON.stringify(contents)).toString('base64')}"))
        import datetime, json, uuid
        def fixture_profile(key, name):
            profile = data / "codex" / key
            profile.mkdir(parents=True)
            (profile / "togle-profile.json").write_text(json.dumps(dict(provider="codex",id=profile.name,name=name)))
            (profile / "auth.json").write_text("{}")
            # Deliberately start the service profile idle. The real host must
            # verify the account and usage, even in the fastest test run.
            ago = 600 if key in ("profile-1","profile-93") else 0
            if ago:
                (profile / "togle-account.json").write_text(json.dumps(dict(kind="chatgpt",user="fixture",workspace="test-workspace")))
                (profile / "allow-usage-fixture").write_text("local-only")
                os.utime(profile / "auth.json", (time.time()-ago-90,)*2)
            timestamp = (datetime.datetime.now(datetime.timezone.utc)+datetime.timedelta(milliseconds=2,seconds=-ago)).isoformat(timespec="milliseconds").replace("+00:00","Z")
            uid = str(uuid.uuid4())
            sessions = profile / "sessions" / timestamp[:4] / timestamp[5:7] / timestamp[8:10]
            sessions.mkdir(parents=True)
            limits = dict(limit_id="codex",plan_type="plus",primary=dict(used_percent=44,window_minutes=300,resets_at=int(time.time())+3600))
            row = lambda kind,body: json.dumps(dict(type=kind,timestamp=timestamp,payload=body))+"\\n"
            (sessions / ("rollout-"+timestamp[:19].replace(":","-")+"-"+uid+".jsonl")).write_text(
                row("session_meta",dict(id=uid,timestamp=timestamp,source="cli",cwd=str(data / "shared")))+
                row("event_msg",dict(type="token_count",rate_limits=limits)))
        fixture_profile("profile-1", "Server reports")
    (data / "shared").mkdir()
    cli = root / "codex-fixture"
    cli.write_bytes(base64.b64decode("${Buffer.from(program).toString('base64')}"))
    cli.chmod(0o700)
    env = dict(os.environ, TOGLE_NATIVE_DEV_DATA=str(data), XDG_CONFIG_HOME=str(root / "config"),
        TOGLE_NATIVE_SHARED_FOLDER=str(data / "shared"), TOGLE_NATIVE_HEADLESS="1",
        TOGLE_NATIVE_FIND_AGENTS="0", TOGLE_NATIVE_SHARE_ALL="0",
        TOGLE_NATIVE_ACCOUNT_URL="${settings.accountUrl}", TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY="${settings.key}",
        TOGLE_NATIVE_RELAY_URL="${settings.relay}", TOGLE_NATIVE_CODEX=str(cli),
        TOGLE_GHOSTTY_VT=str(version / "libghostty-vt.so"))
    address = root / "host.sock"
    (root / "cli").symlink_to(version / "togle-native-host")
    process = subprocess.Popen([version / "togle-native-host", address, "serve"], cwd=root, env=env,
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    for _ in range(300):
        if process.poll() is not None:
            raise RuntimeError("test host did not start")
        if address.is_socket():
            print("ready")
            break
        time.sleep(.05)
    # The phone path reopens SSH for separate permission reviews on the
    # disposable server. Leave time for both cold starts and UI polling.
    deadline = time.monotonic() + (1500 if data != root else 600)
    if data != root:
        # A mailbox profile remains reserved after its job is paused.
        # Introduce an independent account after the service review. This
        # preserves the two-computer, single-eligible-profile fixture above.
        while process.poll() is None and time.monotonic() < deadline:
            if (data / "service-checks.jsonl").is_file():
                fixture_profile("profile-93", "Server tasks")
                break
            time.sleep(.25)
    assert process.wait(timeout=max(1, deadline-time.monotonic())) == 0
    if data != root:
        runs=data / "service-checks.jsonl"
        print("service-checks", len(runs.read_text().splitlines()) if runs.is_file() else 0)
        usage=data / "codex" / "profile-1" / "usage-reads.txt"
        print("usage-reads", len(usage.read_text().splitlines()) if usage.is_file() else 0)
        tasks=data / "codex" / "profile-93" / "usage-reads.txt"
        print("schedule-reads", len(tasks.read_text().splitlines()) if tasks.is_file() else 0)
        requests=data / "workspace-requests.jsonl"
        print("model-calls", len(requests.read_text().splitlines()) if requests.is_file() else 0)
finally:
    if process is not None and process.poll() is None:
        process.terminate()
        process.wait(timeout=8)
    if root.resolve() == root and os.path.samestat(identity, root.stat()):
        shutil.rmtree(root)
    print("closed")
`)
  let server
  let checked = false
  try {
    await until(() => {
      if (child.exitCode != null) throw new Error('The server fixture could not start')
      return output.includes('ready')
    },'the isolated Rust VPS socket',groupModel ? 80 : 35)
    server = await ipc({port,host:'127.0.0.1'})
    assert.equal((await server.call('host_info')).result,'host_info')
    await check({server,folder:shared,setup:(email,operation)=>enrollment(alias,root,email,operation)})
    checked = true
  } finally {
    if (server) {
      const rows = (await server.call('list').catch(() => undefined))?.data ?? []
      for (const row of rows.filter(row => !row.ended)) {
        if ((await server.call('acquire',{session:row.id})).result === 'acquired') await server.call('stop',{session:row.id})
      }
      await until(async () => (await server.call('shutdown')).result === 'ok', 'the disposable server is idle')
      server.close()
    }
    assert.equal(await finished,0,'isolated VPS host exited cleanly')
    assert(output.includes('closed'))
    if(groupModel && checked) assert(Number(output.match(/usage-reads (\d+)/)?.[1])>0,'the VPS verified its idle account')
    if(groupModel && checked && app && goalModel) assert(Number(output.match(/schedule-reads (\d+)/)?.[1])>0,'the VPS verified the idle schedule profile')
    if(groupModel && checked) assert.equal(output.match(/service-checks (\d+)/)?.[1],app&&goalModel?'1':'0','Only approved service checks reached the VPS')
    if(groupModel && checked) assert.equal(output.match(/model-calls (\d+)/)?.[1],app?'1':'0','Only the requested Geni call reached the VPS model')
  }
}

async function enroll({server, state, manage, email, mailboxRows, codeFromMail, until,setup}) {
  const info = async () => (await server.call('device_setup')).data
  const previous = new Set((await mailboxRows()).map(row => row.ID))
  await delay(1300)
  assert.equal(await setup(email,{step:'inspect'}),'signed_out')
  assert.equal(await setup(email,{step:'send_code'}),'code_sent')
  const code = await codeFromMail(previous)
  await until(async () => !(await info()).busy,'the remote fixture finishes sending')
  assert.equal(await setup(email,{step:'verify',code}),'signed_in')
  assert.equal(await setup('different@example.test',{step:'inspect'}),'account_mismatch')
  await until(async () => (await info()).email === email,'the server fixture account')
  assert.equal((await manage('invite')).result,'device_setup')
  const invitation = await until(async () => (await state()).manager?.invite?.code,'a disposable VPS invitation')
  assert.equal(await setup(email,{step:'join',invitation,name:serverName}),'waiting_for_approval')
  const peer = await until(async () => {
    const invite = (await state()).manager?.invite
    return invite?.stage === 'review' && invite
  },'the Native manager reviews the server')
  assert.equal(peer.name,serverName)
  assert.equal(peer.role,'Server')
  assert(!(await info()).paired,'approval must still be pending')
  assert.equal((await manage('approve',{device:peer.device})).result,'device_setup')
  const manager = await until(async () => (await info()).hosts.find(host => host.name === 'Native fixture manager')?.device,
    'the test server sees the manager')
  await until(async () => !(await state()).manager?.invite,'the server acknowledges pairing')
  assert((await state()).hosts.some(host => host.device === peer.device && host.server))
  assert.equal(await setup(email,{step:'inspect'}),'already_paired')
  console.log('VPS setup confirmed the account, rejected a mismatched account, waited for manager approval and kept the saved membership.')
  return {manager,device:peer.device,info}
}

export async function reviewServer(options) {
  const {owner, until, terminalInput, stopFixture, pairPhone, app, manage} = options
  await onTestServer(options, async ({server,folder,setup}) => {
    const {manager,device,info} = await enroll({...options,server,setup})
    if(options.groupModel) {
      await verifyServerGroup({...options,server,device,manager,info,serverFolder:folder,
        reviewAccess:request=>setup(options.email,{step:'share',request}),
        reviewAssistant:request=>setup(options.email,{step:'assistant',request})})
      assert.equal((await manage('remove',{device})).result,'device_setup')
      await until(async () => !(await options.state()).hosts.some(row => row.device === device),'test server unpaired')
      return
    }
    const permission = async (device, what, enabled) => {
      const result = await server.call('set_device_'+what,{device,enabled})
      assert.equal(result.result,'device_setup')
    }
    const saved = await server.call('save_profile',{provider:'codex',name:profileName})
    assert.equal(saved.result,'profile')
    const started = await server.call('launch_profile',{provider:'codex',id:saved.data.id,folder})
    assert.equal(started.result,'started',JSON.stringify(started))
    const {id:session} = started.data
    const task = String(session)
    const list = async () => (await server.call('list')).data
    const master = async () => (await list()).find(row => row.id === session)
    const chat = async () => (await server.call('codex_chat',{session})).data
    const output = async () => Buffer.from((await server.call('read',{session,after:0})).data.bytes).toString()
    await until(async () => (await chat()).ready && (await output()).includes('Fresh CLI'),'the isolated server CLI starts')
    const shells = []
    for (let i = 0; i < 2; i++) {
      const result = await server.call('open_shell',{parent:session})
      assert.equal(result.result,'started')
      shells.push(result.data)
    }
    const draft = await server.call('codex_draft',{session,version:(await chat()).draft.version,text:'Server private input'})
    assert.equal(draft.result,'draft')
    const stop = async () => {
      await terminalInput(server,session,'exit')
      await until(async () => {
        const row = await master()
        return row.ended && row.can_resume
      }, 'one verified stopped Codex thread')
    }
    const resumed = async previous => {
      await until(async () => (await chat()).ready && (await output()).includes('Original thread resumed'),
        'the server CLI received its own original ID')
      const rows = await list()
      assert.equal(rows.filter(row => row.id === session || row.cli).length,1)
      const current = rows.find(row => row.id === session)
      assert(!current.ended && current.pid !== previous.pid)
      assert.equal(current.folder,previous.folder)
      assert.deepEqual(current.cli,previous.cli)
      assert.deepEqual(rows.filter(row => row.parent === session && !row.ended).map(row => row.pid).sort(),
        shells.map(row => row.pid).sort())
      assert.deepEqual((await chat()).draft,draft.data)
      return current
    }
    const wait = ticket => until(async () => {
      const view = await owner.call('device_read',{ticket})
      if (view.result !== 'device_read_pending') return view
    },'the managing computer receives a VPS response')
    const read = async () => {
      const started = await owner.call('start_device_read',{device,task,rich_chat:true})
      assert.equal(started.result,'device_read_ticket')
      const view = await wait(started.data)
      if (view.result === 'paired_chat') return view.data
    }
    const act = async offer => {
      const started = await owner.call('start_device_chat_action',{device,task,request:{kind:'continue',offer}})
      assert.equal(started.result,'device_chat_ticket')
      return (await wait(started.data.ticket)).result
    }
    await stop()
    await permission(manager,'chat',true)
    const readOnly = await until(read, 'the manager opens saved VPS history')
    assert(!readOnly.continuation)
    await permission(manager,'terminal',true)
    const view = await read()
    assert(view.continuation && view.terminal)
    assert.equal(await act(view.continuation),'ok')
    const running = await resumed(started.data)
    assert.equal(await act(view.continuation),'error')
    console.log('The Native desktop resumed one saved VPS thread. Two shells kept their PIDs and the server draft stayed private.')
    const review = options.goalModel && await checkServerGoal({...options, permission, device, manager, session, server,
      profileName, chat, output, master, running, list, shells, draft})
    if (app) {
      await stop()
      const phoneId = await pairPhone()
      await until(async () => (await info()).phones.some(row => row.device === phoneId),'VPS learned the approved phone')
      await permission(phoneId,'chat',true)
      const {tapLabel,seeLabel,seeSession,tapControlForSession,seeSummary,seeTerminalText,capture} = app
      await tapLabel('Agents')
      await until(() => seeSession(started.data.label),'the test server item in Android Agents',30)
      await tapControlForSession(started.data.label)
      await until(() => seeLabel('Read-only conversation') && seeSummary('Terminal access'), 'a read-only server conversation')
      assert(!seeLabel('Continue') && !seeLabel('Open terminal'))
      capture('android-native-server-view-only.png')
      await permission(phoneId,'terminal',true)
      await until(() => seeLabel('Continue') && seeLabel('Open terminal'), 'the phone gets its own server continuation')
      assert(!seeSummary(draft.data.text))
      capture('android-native-server-continue.png')
      const old = await read()
      assert(old.continuation)
      await tapLabel('Continue')
      await resumed(running)
      assert.equal(await act(old.continuation),'error')
      await until(() => seeLabel('Message Codex') && seeLabel('Open terminal'), 'the server accepts replies on the phone')
      assert(!seeSummary(draft.data.text))
      await tapLabel('Open terminal')
      await until(() => seeTerminalText('Original thread resumed') && seeLabel('Terminal 2') && seeLabel('Terminal 3'),
        'one resumed master and both server shells on the Native phone',30)
      capture('android-native-server-resumed.png')
      if (review) await review.phone(app,phoneId)
      await permission(phoneId,'terminal',false)
      await until(() => !seeLabel('Paste') && !seeLabel('Add terminal'), 'the open server lease is revoked')
      await permission(phoneId,'chat',false)
      console.log('LDPlayer continued the same server item with independent access. Windows could not replay its old offer and the phone lost the terminal on revocation.')
    }
    if (review) await review.clear()
    await permission(manager,'chat',false)
    for (const {id} of shells) await stopFixture(server,id)
    await stopFixture(server,session)
    assert.equal((await manage('remove',{device})).result,'device_setup')
    await until(async () => !(await options.state()).hosts.some(row => row.device === device),'test server unpaired')
  })
}
