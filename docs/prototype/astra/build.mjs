process.env.NODE_ENV='production'
const { build }=await import('vite')
const {default:react}=await import('@vitejs/plugin-react')
import { fileURLToPath } from 'node:url'
import { readFileSync,writeFileSync,existsSync,mkdirSync } from 'node:fs'
import { join,resolve } from 'node:path'
import {createHash} from 'node:crypto'
import {staticCases} from './static-cases.mjs'

const here = fileURLToPath(new URL('.', import.meta.url))
const root = resolve(here, '../../..')
const read = name => readFileSync(join(root, name), 'utf8')
const uri = (filename,mime='image/png')=>'data:'+mime+';base64,'+readFileSync(join(root,filename)).toString('base64')
const icon=uri('build/icon.svg','image/svg+xml')
const assets={icon,agy:uri('native/terminal/src/ui/agent_marks/antigravity-acp.png')}
assets.grok=uri('native/terminal/src/ui/agent_marks/grok-build.png')
assets.opencode=uri('native/terminal/src/ui/agent_marks/opencode.png')
assets.hermes=uri('native/assets/icons/hermes.png')
for(const id of ['geniBase','geniInner','geniOrbit','geniOuter','geniSpark','codex','claude']) assets[id]=uri('native/assets/icons/'+id+'.png')
const output=await build({
 root:here,configFile:false,plugins:[react()],logLevel:'error',define:{__art:JSON.stringify(assets),'process.env.NODE_ENV':JSON.stringify('production')},
 build:{target:'es2022',write:false,minify:true,cssCodeSplit:false,lib:{entry:join(here,'main.jsx'),formats:['iife'],name:'Astra'},rolldownOptions:{output:{codeSplitting:false}}}
})
const compiled=(Array.isArray(output)?output[0]:output).output.filter(f=>f.type==='chunk')
if(compiled.length!==1)throw Error('Expected one offline script')
const js=compiled[0].code.replace(/<\/script/gi,'<\\/script')
const digest=createHash('sha256').update(js).digest('base64')
let css=''
for (const [family,file] of [['Inter','inter'],['Bricolage','bricolage-grotesque']]){
 css+="@font-face{font-family:"+family+";src:url('"+uri('node_modules/@fontsource-variable/'+file+'/files/'+file+'-latin-wght-normal.woff2','font/woff2')+"') format('woff2');font-weight:100 900;font-display:swap}\n"
}
for(const name of ['base','mail','work','geni','small','workspace','day','planner','connections','settings','live','goals','sessions','terminal-prompt','team-chat','check-status','casebook','plans','roadmap','app-control']) css+=readFileSync(join(here,name+'.css'),'utf8')+'\n'
const licenses=['react','react-dom','scheduler','@fontsource-variable/inter','@fontsource-variable/bricolage-grotesque'].map(name=>{
 const path='node_modules/'+name+'/LICENSE'
 return existsSync(join(root,path))?name+'\n'+read(path):''
}).join('\n').replaceAll('--','- -')
const html='<!doctype html>\n<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover"><meta name="color-scheme" content="dark light"><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'sha256-'+digest+'\'; style-src \'unsafe-inline\'; img-src data:; font-src data:; connect-src \'none\'; form-action \'none\'; base-uri \'none\';object-src \'none\'"><title>Togle Astra · Interactive design</title><link rel="icon" href="'+icon+'"><style>'+css+'</style></head><body><!-- Togle Astra · Standalone design prototype · Sample data only --><div id="app"></div><noscript>'+staticCases()+'</noscript><script>'+js+'</script>\n<!--\n'+licenses+'\n--></body></html>\n'
const dir=join(root,'dist-prototype')
mkdirSync(dir,{recursive:true})
const path=join(dir,'togle-astra-design.html')
if(existsSync(path)&&!readFileSync(path,'utf8').includes('Togle Astra · Standalone design prototype'))throw Error('Refusing to replace an unrelated file')
writeFileSync(path,html)
console.log(path+' · '+Buffer.byteLength(html)+' bytes')
