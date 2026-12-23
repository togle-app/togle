/** Reuse the reviewed file:// preview in a single offline file. No server or runtime loader. */
import { createHash } from 'node:crypto'
import { readFileSync, mkdirSync, writeFileSync } from 'node:fs'
import path from 'node:path'

const root = import.meta.dirname
const destination = path.resolve(root,'../../dist-prototype')
const file = name => readFileSync(path.resolve(root,name))
const read = name => file(name).toString('utf8').replaceAll('\r\n','\n')
const asset = (type,name) => 'data:'+type+';base64,'+file(name).toString('base64')
const hashes = []
const script = body => {
  if (/<\/script\b/i.test(body)) throw new Error('Unexpected script terminator in the preview')
  hashes.push("'sha256-"+createHash('sha256').update(body).digest('base64')+"'")
  return '<script>'+body+'</script>'
}
const style = name => {
  const text = read(name)
  if (/<\/style\b/i.test(text)) throw new Error('Unexpected style terminator in '+name)
  return '<style>'+text+'</style>'
}
const html = read('index.html')
const names = [...html.split('<select id="example"')[1].split('</select>')[0].matchAll(/<option value="([\w-]+)">/g)].map(m=>m[1])
const examples = Object.fromEntries(names.map(name=>[name,asset('image/png','examples/'+name+'.png')]))
const frames = {}
for (const name of ['desktop','phone']) {
  frames[name] = '<!doctype html><html lang="en"><head><meta charset="utf-8">'+
    '<meta name="viewport" content="width=device-width, initial-scale=1">'+style('out/'+name+'.css')+
    '</head><body><div id="root">Loading preview…</div>'+script(read('out/'+name+'.js'))+'</body></html>'
}
const data = JSON.stringify({examples,frames}).replaceAll('<','\\u003c')
const boot = script('window.toglePreviewAssets='+data+';\n'+read('prototype.js').replaceAll('</script>', '<\\/script>'))
const policy = "default-src 'none'; script-src "+hashes.join(' ')+"; style-src 'unsafe-inline'; img-src data:; font-src data:; frame-src 'self' about:; connect-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'"
const exported = html
  .replace(/<meta http-equiv="Content-Security-Policy" [^>]+>/,()=>'<meta http-equiv="Content-Security-Policy" content="'+policy+'">')
  .replace('href="../../build/icon.svg"',()=>'href="'+asset('image/svg+xml','../../build/icon.svg')+'"')
  .replace(/<link rel="stylesheet" href="([^"]+)">/g,(_,name)=>style(name))
  .replace('<script defer src="prototype.js"></script>','')
  .replace('target="_blank" rel="noopener" href="../../src/shared/geni-operations.ts"',
    ()=>'download="geni-operations.ts" href="'+asset('text/plain','../../src/shared/geni-operations.ts')+'"')
  .replace('</body>',()=>boot+'</body>')
mkdirSync(destination,{recursive:true})
const output = path.join(destination,'Togle.html')
writeFileSync(output,exported)
console.log(output,Buffer.byteLength(exported),'bytes ·',Object.keys(examples).length,'examples')
