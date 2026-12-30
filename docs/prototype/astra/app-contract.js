// Astra design contract. Everything in this file is sample data. The
// prototype does not open a socket, expose window methods or start a CLI.
export const providers={claude:'Claude Code',codex:'Codex',antigravity:'Antigravity'}
const account={type:'string',enum:['work','personal']}
const short=(maxLength,pattern)=>({type:'string',minLength:1,maxLength,...(pattern?{pattern}:{})})
const object=(properties,required=Object.keys(properties))=>({type:'object',properties,required,additionalProperties:false})
const array=(items,maxItems)=>({type:'array',items,minItems:1,maxItems,uniqueItems:true})
const provider={type:'string',enum:Object.keys(providers)}
// Slot distinguishes multiple profiles of one provider in the same account.
// The caller has no way to supply a credential, a directory or an internal profile ID.
const agent=object({provider,account,slot:{type:'integer',enum:[2,3,4,5,6]}},['provider','account'])
const methods=['describe','request','status','cancel','events']
const count={type:'integer',minimum:0}
const id=short(64,'^[A-Za-z0-9][A-Za-z0-9_-]*$')
const pages={type:'string',enum:['today','tasks','inbox','calendar','rooms','devices']}
const action=(label,description,input,result,example)=>({label,description,input,result,example})
export const actions={
 'agents.setup':action('Set up agents',
  'Check profiles on this computer. The owner chooses profiles and folders. Use a second row with slot 2 for another profile of the same provider. Ready sessions can open while another sign-in waits. Antigravity uses the current terminal sign-in only. No prompts are typed.',
  object({agents:array(agent,12),open:{type:'boolean'}}),
  object({ready:count,opened:count,reused:count,skipped:count}),
  {agents:[{provider:'claude',account:'work'},{provider:'codex',account:'work'},{provider:'antigravity',account:'work'}],open:true}),
 'today.summary':action('Check Today',
  'Share local counts for one account as of owner review. No titles, messages, event names, paths or agent output. Missing sources count as unavailable.',
  object({account}),object({needsAttention:count,running:count,upcoming:count,unavailable:count}),{account:'work'}),
 'tasks.create':action('Create a task',
  'Add one task without assigning an agent, scheduling a run or editing files.',
  object({account,title:short(120)}),object({created:{const:true}}),{account:'work',title:'Check the export on staging'}),
 'teams.create':action('Create a team',
  'The owner can include eligible local sessions from one account. No old history, invitations to other people or messages are included.',
  object({account,name:short(60)}),object({members:count}),{account:'work',name:'release'}),
 'inbox.draft':action('Prepare an email draft',
  'The owner chooses the original email on this computer. Keep an existing draft. Sending is a separate decision in Inbox.',
  object({account,text:short(1200)}),object({drafted:{const:true}}),
  {account:'work',text:'I’m checking the export and will follow up when I have the staging result.'}),
 'workspace.open':action('Open a view',
  'Navigate on the owner’s screen. This does not return the contents of the view.',
  object({page:pages}),object({opened:pages}),{page:'calendar'})
}
export const examples=Object.keys(actions)
export const example=(name,n=1)=>({v:1,method:'request',id:'demo-'+n,action:name,input:structuredClone(actions[name].example)})
export const contract={
 name:'Togle app actions',version:1,stage:'Astra proposal · offline example',
 transports:{
  desktop:'Owner UI and Ask Geni use the same local action definitions. Owner confirmation is a separate host operation.',
  mcp:'Proposed tools togle_app_describe, togle_app_request, togle_app_status, togle_app_cancel and togle_app_events. The adapter supplies v and method. No approval tool.',
  cli:'Proposed togle app --json. Read one JSON request from standard input. Return one JSON result. No interactive terminal UI.',
  host:'Local session host. Bind requests and receipts to the authenticated caller and owner workspace outside the payload. No public HTTP listener. No relay access implied.'
 },
 policy:[
  'Only the host assigns caller identity. A message never confers the other session’s app access.',
  'Discovery returns supported actions and input shapes. It never lists private resources.',
  'Each request is a proposal. A person reviews it in their own Togle window. Private sign-in and sensitive approvals require a trusted handoff outside the controlling agent.',
  'Use the same id and identical input on retry. A different payload with the same id returns id_conflict. A receipt is scoped to its caller.',
  'Cancel pending work. Stop access to reject new proposals and cancel outstanding ones. Completed sign-ins and sessions stay open.',
  'Recheck the owner, target profiles, visible resources, instructions, source versions and membership at commit. Do not use titles or email addresses as durable identifiers.',
  'No action approves another request, changes trust, exposes credentials, pastes terminal input, publishes, sends or deletes. Agents see only their own receipts.',
  'The preview stores requests only until reset. A native implementation needs durable receipts, bounded retention and reconciliation of interrupted work before any retry.'
 ],
 methods:{
  describe:object({v:{const:1},method:{const:'describe'}}),
  request:{oneOf:examples.map(name=>object({v:{const:1},method:{const:'request'},id,action:{const:name},input:actions[name].input}))},
  status:object({v:{const:1},method:{const:'status'},id}),
  cancel:object({v:{const:1},method:{const:'cancel'},id}),
  events:object({v:{const:1},method:{const:'events'},after:count})
 },
 actions,
 statuses:{needs_user:'Wait for the owner in Togle. Poll status or events with the same caller.',waiting_for_sign_in:'Only the person can finish provider setup.',done:'Read the result for the reviewed action.',declined:'Owner declined. Do not retry automatically.',cancelled:'Remaining steps stopped. Completed sign-ins and sessions stay open.'},
 errors:{invalid_request:'Check the version, method, id and input against describe.',unsupported:'Choose an action from describe.',unavailable:'Open Togle locally or ask the owner to review access.',not_found:'No matching receipt for this caller.',id_conflict:'Check the original receipt. Use a new id only for different work.',busy:'A previous request still needs the owner. Check its status.',full:'This example is full. Reset the example to clear sample history.'},
 response:{describe:'v, actions with label, description, input and result',request:'v, id, action, status and result only when done',status:'Same receipt as request',cancel:'Current receipt. A completed action stays done.',events:'v, cursor and ordered events newer than after, scoped to this caller',failure:'v, error, message'}
}
export const validText=(text,max)=>typeof text==='string'&&!!text.trim()&&[...text].length<=max&&!/[\u0000-\u001f\u007f-\u009f\u200b\u202a-\u202e\u2066-\u2069\ufeff]/u.test(text)
// Validate the same small schema subset that discovery advertises.
export function matches(schema,x){
 if(schema.oneOf)return schema.oneOf.filter(option=>matches(option,x)).length===1
 if(Object.hasOwn(schema,'const'))return schema.const===x
 if(schema.enum)return schema.enum.includes(x)
 if(schema.type==='boolean')return typeof x==='boolean'
 if(schema.type==='integer')return Number.isSafeInteger(x)&&x>=schema.minimum
 if(schema.type==='string')return validText(x,schema.maxLength)&&(!schema.pattern||new RegExp(schema.pattern).test(x))
 if(schema.type==='array')return Array.isArray(x)&&x.length>=schema.minItems&&x.length<=schema.maxItems&&
  x.every(item=>matches(schema.items,item))&&new Set(x.map(stable)).size===x.length
 if(schema.type==='object')return !!x&&typeof x==='object'&&!Array.isArray(x)&&schema.required.every(k=>Object.hasOwn(x,k))&&
  Object.keys(x).every(k=>Object.hasOwn(schema.properties,k)&&matches(schema.properties[k],x[k]))
 return false
}
export const stable=x=>Array.isArray(x)?'['+x.map(stable).join(',')+']':x&&typeof x==='object'?
 '{'+Object.keys(x).sort().map(k=>JSON.stringify(k)+':'+stable(x[k])).join(',')+'}':JSON.stringify(x)
export const validCall=body=>methods.includes(body?.method)&&matches(contract.methods[body.method],body)
