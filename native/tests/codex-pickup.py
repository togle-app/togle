"""Windows-only offline Codex 0.180.0 pickup on Continue and on a fresh terminal.

Run from native with python tests/codex-pickup.py <codex.exe> <host-lib-test.exe>.
Both arguments must be absolute. The provider and MCP peer are local fixtures.
"""
from pathlib import Path
def write(p,s):
 p.write_text(s,encoding="utf-8",newline="\n")
import os, subprocess, tempfile, json
base=Path('target/universal').resolve()
base.mkdir(exist_ok=True,parents=True)
def envfor(provider):
 root=Path(tempfile.mkdtemp(prefix=provider+'-',dir=base))
 env={k:os.environ[k] for k in ('SYSTEMROOT','WINDIR','COMSPEC','PATHEXT','PROCESSOR_ARCHITECTURE','NUMBER_OF_PROCESSORS','SYSTEMDRIVE') if k in os.environ}
 env.update({k:str(root) for k in ('HOME','USERPROFILE','GROK_HOME','HERMES_HOME','APPDATA','LOCALAPPDATA','TEMP','TMP','XDG_DATA_HOME','XDG_CONFIG_HOME','XDG_CACHE_HOME','XDG_STATE_HOME')})
 env.update({'NO_COLOR':'1','DISABLE_AUTOUPDATER':'1','GROK_DISABLE_AUTO_UPDATE':'1','GROK_DISABLE_TELEMETRY':'1','DO_NOT_TRACK':'1','HERMES_NO_UPDATE_CHECK':'1','PYTHONDONTWRITEBYTECODE':'1','PIP_NO_INDEX':'1','UV_OFFLINE':'1','HTTP_PROXY':'http://127.0.0.1:1','HTTPS_PROXY':'http://127.0.0.1:1','ALL_PROXY':'http://127.0.0.1:1','NO_PROXY':'127.0.0.1,localhost','PATH':os.pathsep.join([str(Path(os.environ['SYSTEMROOT'])/'System32'),os.environ['SYSTEMROOT']])})
 return env,root
import sys
prog,host=map(Path,sys.argv[1:])
assert all(p.is_absolute() and p.is_file() for p in (prog,host))
e,r=envfor('codex')
e.update(CODEX_HOME=str(r),CODEX_DISABLE_UPDATE_CHECK='1',CODEX_DISABLE_TELEMETRY='1',OPENAI_BASE_URL='http://127.0.0.1:1/v1')
import time,ctypes,socket,struct,base64
w=r/'work'
w.mkdir()
h=r/'account'
h.mkdir()
t=r/'temp'
t.mkdir()
e.update(TEMP=str(t),TMP=str(t),CODEX_HOME=str(h),NO_PROXY='127.0.0.1,localhost')
sock=r/'.t'/'s'
print(len(str(sock)))
def sendrpc(s,req):
 b=json.dumps(req).encode(); mask=os.urandom(4)
 s.sendall(b'\x81'+(bytes([128+len(b)]) if len(b)<126 else b'\xfe'+len(b).to_bytes(2,'big'))+mask+bytes(x^mask[i%4] for i,x in enumerate(b)))
def readrpc(s):
 def take(n):
  d=b''
  while len(d)<n:
   v=s.recv(n-len(d))
   if not v:raise EOFError
   d+=v
  return d
 code,n=take(2)
 if n==126:n=int.from_bytes(take(2),'big')
 if n==127:n=int.from_bytes(take(8),'big')
 return json.loads(take(n))
def rpc(s,i,m,p={}):
 sendrpc(s,dict(id=i,method=m,params=p))
 while 1:
  response=readrpc(s)
  if response.get('id')==i:return response
def con():
 addr=struct.pack('H',1)+str(sock).encode()+b'\0'
 for _ in range(80):
  s=socket.socket(1,1,0)
  if not ctypes.windll.ws2_32.connect(ctypes.c_size_t(s.fileno()),addr,len(addr)):break
  s.close()
  time.sleep(.05)
 else:raise Exception('socket failed')
 s.settimeout(6)
 s.sendall(b'GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: '+base64.b64encode(os.urandom(16))+b'\r\nSec-WebSocket-Version: 13\r\n\r\n')
 d=b''
 while b'\r\n\r\n' not in d:d+=s.recv(1)
 print('init',rpc(s,1,'initialize',{'clientInfo':{'name':'togle_mail','version':'1'},'capabilities':{'experimentalApi':True}}))
 sendrpc(s,dict(method="initialized"))
 return s
def serve():
 return subprocess.Popen([prog,'app-server','--listen','unix://'+str(sock)],env=e,cwd=w,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)

import threading,http.server
requests=[]
class Mock(http.server.BaseHTTPRequestHandler):
 def log_message(*a):pass
 def do_GET(self):
  self.send_response(404);self.end_headers()
 def do_POST(self):
  data=self.rfile.read(int(self.headers.get('Content-Length')))
  req=json.loads(data)
  requests.append(req)
  print('POST',self.path,[(e.get('type'),e.get('role')) for e in req.get('input',[])][-7:])
  self.send_response(200);self.send_header("Content-Type","text/event-stream");self.send_header("Connection","close");self.end_headers()
  def event(t,**args):
   self.wfile.write(('event: '+t+'\ndata: '+json.dumps(dict(type=t,**args))+'\n\n').encode())
  event("response.created",response={"id":"r1","status":"in_progress"})
  if 2 <= len(requests) <= 4:
   index=len(requests)-2
   name,args=[("check_messages",{}),("goal_status",{"goal":goal,"confirm":True}),("finish_goal",{"goal":goal,"summary":"Inbox fixture verified"})][index]
   event("response.output_item.done",item={"type":"function_call","name":name,"namespace":"mcp__togle","arguments":json.dumps(args),"call_id":f"call_{index}","id":f"fc_{index}"})
  else:event("response.output_item.done",item={"type":"message","role":"assistant","id":"m1","content":[{"type":"output_text","text":"Synthetic response."}]})
  event("response.completed",response={"id":"r1","status":"completed","output":[]})
m=http.server.ThreadingHTTPServer(('127.0.0.1',0),Mock)
threading.Thread(target=m.serve_forever,daemon=True).start()
cfg=f"""model = "gpt-5"
model_provider = "synthetic"
check_for_update_on_startup = false
approval_policy = "on-request"
sandbox_mode = "read-only"
[model_providers.synthetic]
name = "Synthetic"
base_url = "http://127.0.0.1:{m.server_port}/v1"
wire_api = "responses"
[projects.'{w}']
trust_level = "trusted"
"""
write(h/'config.toml',cfg)

goal="goal-"+os.urandom(8).hex()
write(w/"goal-id",goal)
stub=r/'mail.py'
write(stub,"""import sys,json
for line in sys.stdin:
 req=json.loads(line)
 if 'id' not in req: continue
 method=req['method']
 if method=='initialize':
  result={"protocolVersion":req["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"togle","version":"1"}}
 elif method=='tools/list':
  result={"tools":[{"name":name,"description":name,"inputSchema":{"type":"object","properties":props},"annotations":{"readOnlyHint":True}} for name,props in (
      ("check_messages",{}),("goal_status",{"goal":{"type":"string"},"confirm":{"type":"boolean"}}),("finish_goal",{"goal":{"type":"string"},"summary":{"type":"string"}}))]}
 elif method=='tools/call':
  name=req["params"]["name"]
  with open("goal-id") as f:goal=f.read()
  if name=="check_messages":
   output={"received":["pending-alpha","pending-bravo"],"goals":[{"context":{"goal":goal,"member":{"role":"Coordinator"}},"text":"Improve the Inbox experience, discuss it with Design Reviewer, implement it with Opensource and Stu, and test everything.".ljust(3000,"X")}]}
   with open("collect.log","a",newline="") as f:f.write("check\\n")
  else:
   assert req["params"]["arguments"]["goal"]==goal
   if name=="goal_status":assert req["params"]["arguments"]["confirm"] is True
   if name=="finish_goal":assert req["params"]["arguments"]["summary"]=="Inbox fixture verified"
   with open("actions.log","a",newline="") as f:f.write(name+" "+goal+"\\n")
   output={"confirmed":goal}
  result={"content":[{"type":"text","text":json.dumps(output)}]}
 else:result={}
 print(json.dumps(dict(jsonrpc="2.0",id=req["id"],result=result)),flush=True)
""")
cfg+=f"""
[mcp_servers.togle]
command = '{sys.executable}'
args = ["-I", '{stub}']
cwd = '{w}'
required = true
"""
write(h/'config.toml',cfg)

p=serve()
try:
 s=con()
 result=rpc(s,2,'thread/start',dict(cwd=str(w)))
 assert 'error' not in result,result
 id=result['result']['thread']['id']
 def show():
  a=rpc(s,3,'thread/read',dict(threadId=id,includeTurns=False))
  print({k:v for k,v in a.get('result',{}).get('thread',{}).items() if k in ['id','path','source','cwd','status']})
 show()
 t=rpc(s,4,'turn/start',dict(threadId=id,input=[],toolOutput={'name':'togle_mail','output':'Set up fixture','kind':'toolResult','retain':False}))
 print(str(t)[:240])
 for _ in range(70):
  q=readrpc(s)
  if q.get('method')=='error':print(str(q)[:220])
  if q.get('method')=='turn/completed':break
 saved=rpc(s,11,'thread/read',dict(threadId=id,includeTurns=False))["result"]["thread"]
 assert saved["status"]["type"]=="idle"
 s.close()
finally:
 p.terminate();print(p.communicate(timeout=5)[1][:160])

assert len(requests)==1 and Path(saved["path"]).is_file()
e.update(TOGLE_TEST_THREAD=id,TOGLE_TEST_ROLLOUT=saved["path"],TOGLE_TEST_CODEX=str(prog),TOGLE_PICKUP_FIXTURE=str(r))
expected=[]
for kind in ["continued", "fresh"]:
 # Keep the initial request to compare model and reasoning on both paths.
 # The fresh check leaves the earlier saved thread in the same profile.
 del requests[1:]
 if kind=="fresh":
  e["TOGLE_TEST_FRESH"]="1"
  goal="goal-"+os.urandom(8).hex()
  write(w/"goal-id",goal)
 subprocess.run([host,'--ignored','--exact','codex::mail::offline_codex_pickup','--nocapture'],env=e,cwd=w,check=True,timeout=32)
 assert len(requests)==5,len(requests)
 signal=requests[1]["input"][-1]
 assert signal["type"]=="function_call_output" and signal["name"]=="togle_mail"
 assert "check_messages" in signal["output"]
 assert requests[0]["model"]==requests[1]["model"]
 assert requests[0].get("reasoning")==requests[1].get("reasoning")
 assert all(signal["output"] not in str(i) for i in requests[1]["input"] if i.get("role")=="user")
 assert all(key in str(requests[2]["input"][-1]) for key in ("pending-alpha","pending-bravo",goal,"Coordinator","Improve the Inbox experience","X"*2800))
 expected.extend(["goal_status "+goal,"finish_goal "+goal])
 assert (w/"actions.log").read_text().splitlines()==expected
 print(kind, "one tool-result turn, one MCP collection, two messages, one confirmed and finished fixture goal.")
