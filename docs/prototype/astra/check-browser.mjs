// Optional end-to-end check of the built file. No web server or live accounts.
import assert from 'node:assert/strict'
import {mkdtemp,readFile,rmdir,unlink} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {pathToFileURL} from 'node:url'
import {areas,cases} from './cases.js'
import {checkJourneys} from './check-journeys.mjs'
const playwright=await import(process.env.PLAYWRIGHT_MODULE||'playwright')
const engine=process.env.PLAYWRIGHT_BROWSER||'chromium'
assert.ok(['chromium','firefox','webkit'].includes(engine),'Choose chromium, firefox or webkit')
const html=new URL('../../../dist-prototype/togle-astra-design.html',import.meta.url).href
const browser=await playwright[engine].launch({headless:true})
const ids=cases.filter(c=>c.playable)
const errors=[],overflows=[]
const btn=(page,name)=>page.getByRole('button',{name,exact:true})
const link=(page,id)=>page.evaluate(h=>{location.hash=h},id)
async function open(id,width=1440,height=900){
 const page=await browser.newPage({viewport:{width,height},isMobile:engine!=='firefox'&&width<600,hasTouch:width<600})
 // Windows WebKit can spend several seconds painting two devices with a
 // dialog. Wait for a real click, even while running multiple cases.
 page.setDefaultTimeout(engine==='webkit'?20000:6500)
 page.on('pageerror',e=>errors.push([page.url(),e.message]))
 page.on('console',e=>{if(e.type()==='error')errors.push([page.url(),e.text().slice(0,260)])})
 await page.route('**/*',r=>{
  if(r.request().url().startsWith('file:'))return r.continue()
  errors.push([page.url(),r.request().url().slice(0,80)])
  return r.abort()
 })
 await page.goto(html+'#'+id)
 await page.evaluate(()=>document.fonts.ready)
 return page
}
async function inspect(width,height){
 const page=await open('cases',width,height)
 const choice=page.locator('.book-items button[data-case]')
 assert.equal(await choice.count(),cases.length)
 const names=await choice.evaluateAll(nodes=>nodes.map(x=>x.dataset.case))
 assert.deepEqual(names,cases.map(c=>c.id))
 const checked=new Set()
 // Each hash uses the normal navigation handler and a newly mounted preview.
 for(const c of ids){
  await link(page,'try/'+c.id)
  const bar=page.locator('.trial-bar[data-case="'+c.id+'"]')
  await bar.waitFor()
  const view=page.locator('.preview:visible')
  assert.equal(await view.count(),1,c.id)
  const report=await view.evaluate(async (root)=>{
   await new Promise(resolve=>requestAnimationFrame(()=>resolve()))
   const all=selectors=>Array.from(root.querySelectorAll(selectors)).filter(n=>n.clientWidth)
   // Horizontal scrolling is intentional in the paired-device strip,
   // calendar grid and terminals. Check the chrome and dialog content.
   const clipped=all('.trial-bar,.trial-bar>.row,.modal,.modalbody,.modal>footer,.prefs-content,.room-editor .rows,.topbar,.window-bar,.phone-strip,.dock .geni>header,.library-body,.area-context,.direct-identity,.direct-source,.room-meta,.room-thread,.room-approval,.room-proposal,.room-settings,.room-mentions,.room-composer .room-input,.manage-area,.calendar-header,.area-management')
    .filter(n=>n.scrollWidth>n.clientWidth+3)
    .map(n=>[n.className,n.scrollWidth-n.clientWidth])
   return {layout:root.className,clipped,frames:all('.frame').length,text:all('.frame').map(x=>x.innerText.trim().length)}
  })
  if(report.clipped.length)overflows.push([width,c.id,report.clipped])
  assert.ok(report.layout.includes(c.layout+'-view'),c.id)
  assert.equal(report.frames,c.layout==='both'?2:1,c.id)
  assert.ok(report.text.every(n=>n>15),c.id)
  checked.add(c.id)
  if(engine==='webkit'&&checked.size%50===0)console.log('WebKit '+width+' px · '+checked.size+' cases opened')
 }
 await page.close()
 console.log(checked.size+' interactive cases opened at '+width+' × '+height)
}
async function checkSavedText(){
 for (const theme of ['dark','light']){
  const page=await open('cases')
  if(theme==='light'){
   await btn(page.locator('.casebook'),'Light theme').click()
   await page.waitForSelector('html[data-theme="light"]')
  }
  const contrast=async selectors=>{
   const scores=await page.evaluate(selectors=>{
    // Find the visible surface behind each label, including transparent inputs.
    const rgb=value=>value.match(/[\d.]+/g).map(Number)
    const light=color=>{
     const [r,g,b]=rgb(color).map(c=>c/255).map(c=>c<=.04045?c/12.92:((c+.055)/1.055)**2.4)
     return .2126*r+.7152*g+.0722*b
    }
    return selectors.map(selector=>{
     const node=document.querySelector(selector)
     if(!node?.getClientRects().length)return 0
     let panel=node
     while(panel&&rgb(getComputedStyle(panel).backgroundColor)[3]===0)panel=panel.parentElement
     if(!panel)return 0
     const a=light(getComputedStyle(node).color),b=light(getComputedStyle(panel).backgroundColor)
     return (Math.max(a,b)+.05)/(Math.min(a,b)+.05)
    })
   },selectors)
   scores.forEach((ratio,i)=>assert.ok(ratio>=4.5,theme+' '+selectors[i]+' contrast '+ratio))
  }
  await link(page,'research/roadmap')
  await btn(page.locator('#design-roadmap'),'Recover a stopped task').click()
  await btn(page,'Read the conversation').waitFor()
  await contrast(['.first-turn strong','.first-turn p','.first-turn small'])
  await btn(page,'Read the conversation').click()
  await page.locator('.rmp-turn p').waitFor()
  await contrast(['.rmp-chat .meta','.rmp-turn p','.stopped-session strong'])
  await btn(page,'Continue session').click()
  await page.getByLabel('Codex input').waitFor()
  await contrast(['.rmp-turn b','.rmp-turn>div','.terminal-entry .prompt textarea'])
  await page.close()
 }
 console.log('Saved requests, replies and drafts passed contrast checks in both themes')
}
async function smallReader(){
 const page=await open('cases',320,640)
 const book=page.locator('.casebook')
 const index=book.locator('.book-index')
 const detail=book.locator('.book-page')
 const fits=async selectors=>assert.deepEqual(await page.evaluate(selectors=>Array.from(document.querySelectorAll(selectors))
  .filter(el=>el.clientWidth&&el.scrollWidth>el.clientWidth+3)
  .map(el=>[el.className,el.scrollWidth-el.clientWidth]),selectors),[])
 await index.waitFor()
 await btn(book,'Light theme').click()
 await page.waitForSelector('html[data-theme="light"]')
 await fits('.book-top,.book-filter,.book-caption,.book-items')
 await btn(book,'Decisions').click()
 await book.getByLabel('Decision basis',{exact:true}).selectOption('Pending decision')
 assert.equal(await book.locator('.rule-row').count(),1)
 await fits('.book-top,.book-rules,.rule-row')
 await btn(book,'Browse Open product decisions cases').click()
 await detail.waitFor()
 assert.equal(await detail.getAttribute('data-case'),'decisions-pricing')
 for(const [i,c] of cases.filter(c=>c.type==='open').entries()){
  if(i)await btn(book,'Next case').click()
  await book.locator('.book-page[data-case="'+c.id+'"]').waitFor()
  assert.equal(await btn(book,'Try case').count(),0)
  assert.equal(await detail.locator('h2').innerText(),c.title)
  await fits('.book-top,.book-path,.case-article,.case-notes')
 }
 await btn(book,'All cases').click()
 await btn(index,'Clear filters').click()
 await index.getByLabel('Case type').selectOption('guard')
 assert.equal(await index.locator('[data-case]').count(),cases.filter(c=>c.type==='guard').length)
 await index.getByLabel('Search cases').fill('studio-blocked')
 await index.locator('[data-case="studio-blocked"]').click()
 await btn(book,'Needs work').click()
 await btn(book,'Try case').click()
 await page.locator('.trial-bar[data-case="studio-blocked"]').waitFor()
 await btn(page,'Back to cases').click()
 assert.equal(await btn(book,'Needs work').getAttribute('aria-pressed'),'true')
 await btn(book,'All cases').click()
 assert.equal(await index.getByLabel('Search cases').inputValue(),'studio-blocked')
 await page.close()
 console.log('320 px light theme, decision details, filters, notes and trial return passed')
}
async function reader(){
 for(const width of [390,1440]){
  const roadmap=await open('research/roadmap',width)
  const section=roadmap.locator('#design-roadmap')
  await section.waitFor()
  assert.ok((await section.boundingBox()).y<190)
  assert.ok(await section.evaluate(el=>el.scrollWidth<=el.clientWidth+2))
  await btn(section,'Try the customer update').click()
  await roadmap.locator('.trial-bar[data-case="roadmap-promise"]').waitFor()
  await roadmap.close()
 }
 const archive=await browser.newPage({javaScriptEnabled:false})
 await archive.goto(html)
 assert.equal(await archive.locator('.static-reader details').count(),cases.length)
 await archive.locator('.static-reader summary').first().click()
 await archive.locator('.static-reader details[open]').first().waitFor()
 await archive.close()
 const page=await open('tasks')
 const design=page.locator('.preview:visible')
 const task=design.getByRole('textbox',{name:'Reply to task',exact:true})
 await task.fill('Unsent in Design')
 await btn(design,'Cases').click()
 const book=page.locator('.casebook')
 const field=book.getByLabel('Search cases',{exact:true})
 await btn(book,'Decisions').click()
 assert.equal(await book.locator('.rule-row').count(),areas.length)
 await book.getByRole('textbox',{name:'Search product decisions'}).fill('Teams')
 await btn(book,'Browse Teams cases').click()
 assert.equal(await book.getByLabel('Case area',{exact:true}).inputValue(),'room')
 await btn(book,'Clear filters').click()
 await field.fill('ROOM-01')
 await btn(book,'Needs work').click()
 await book.getByLabel('Review notes',{exact:true}).fill('Check this session on both screens.')
 await btn(book,'Try case').click()
 const trial=page.locator('.preview:visible')
 await btn(trial,'Next instruction').click()
 assert.match(await trial.locator('.trial-prompt').innerText(),/2 of 3/)
 await btn(trial,'Previous instruction').click()
 await trial.locator('.trial-prompt').click()
 await trial.locator('.trial-guide:visible').waitFor()
 await page.keyboard.press('Escape')
 await trial.locator('.trial-guide').waitFor({state:'hidden'})
 await btn(trial,'Team members').click()
 await trial.locator('.rc-members').waitFor()
 await btn(trial,'Restart case').click()
 await trial.locator('.rc-members').waitFor({state:'hidden'})
 await btn(trial,'Back to cases').click()
 assert.equal(await field.inputValue(),'ROOM-01')
 assert.equal(await book.getByLabel('Review notes',{exact:true}).inputValue(),'Check this session on both screens.')
 const downloaded=page.waitForEvent('download')
 await btn(book,'Export all cases and review notes').click()
 const exportFile=await downloaded
 const text=await readFile(await exportFile.path(),'utf8')
 assert.ok(text.includes('Check this session on both screens.'))
 assert.ok(!text.includes('Unsent in Design'))
 for(const c of cases)assert.ok(text.includes('#cases/'+c.id),c.id)
 const note='Review Friday’s plan\n<details>Work & Personal</details> · 東京 💬'
 await book.getByLabel('Review notes',{exact:true}).fill(note)
 const folder=await mkdtemp(join(tmpdir(),'astra-review-'))
 const copy=join(folder,'review.html')
 const local=pathToFileURL(copy).href
 const downloadCopy=async()=>{
  const done=page.waitForEvent('download')
  await btn(book,'Save HTML with all review notes').click()
  await (await done).saveAs(copy)
 }
 try{
  await downloadCopy()
  const source=await readFile(copy,'utf8')
  assert.ok(!source.includes('Unsent in Design'))
  assert.ok(source.includes('react-dom')&&source.includes('Content-Security-Policy'))
  assert.ok(source.includes('&lt;details&gt;Work &amp; Personal&lt;/details&gt;'))
  const saved=await browser.newPage()
  saved.on('pageerror',e=>errors.push(['review copy',e.message]))
  saved.on('console',e=>{if(e.type()==='error')errors.push(['review copy',e.text().slice(0,260)])})
  saved.setDefaultTimeout(4000)
  await saved.goto(local)
  assert.equal(await saved.getByLabel('Review notes',{exact:true}).inputValue(),note)
  assert.equal(await btn(saved,'Needs work').getAttribute('aria-pressed'),'true')
  await btn(saved,'Try case').click()
  await saved.locator('.trial-bar[data-case="room-shared"]').waitFor()
  await saved.close()
  const readable=await browser.newPage({javaScriptEnabled:false})
  await readable.goto(local)
  assert.equal(await readable.locator('#record-room-shared .static-note').textContent(),note)
  await readable.close()
 }finally{
  await unlink(copy).catch(()=>{})
  await rmdir(folder)
 }
 await field.fill('nothing-should-match-this')
 await book.locator('.book-index .case-empty').waitFor()
 await btn(book,'Clear filters').click()
 await book.getByLabel('Review filter').selectOption('issue')
 assert.equal(await book.locator('.book-items button[data-case]').count(),1)
 await btn(book,'Design').click()
 assert.equal(await task.inputValue(),'Unsent in Design')
 await btn(design,'Research').click()
 await btn(design,'Browse cases').click()
 await btn(book,'Research').click()
 await design.locator('.guide').waitFor()
 await link(page,'try/decisions-pricing')
 await page.getByRole('alert').waitFor()
 assert.equal(await btn(book,'Try case').count(),0)
 await link(page,'try/does-not-exist')
 await page.getByText('Case link not found.',{exact:false}).waitFor()
 await page.close()
 console.log('Offline archive, decisions, reader, reviewed HTML, Markdown, invalid links, restart and isolation passed')
}
try{
 const screens=process.argv.slice(2)
 if(!screens.length||screens.includes('reader'))await reader()
 if(!screens.length||screens.includes('reader')||screens.includes('saved-text'))await checkSavedText()
 if(!screens.length||screens.includes('reader')||screens.includes('small-reader'))await smallReader()
 const selected=screens.filter(w=>w.startsWith('try/')).map(w=>w.slice(4))
 if(!screens.length||screens.includes('journeys')||selected.length)await checkJourneys(open,selected)
 for(const w of screens.length?screens.filter(w=>/^\d+$/.test(w)):['1440','390']){
  const width=Number(w)
  await inspect(width,width===320?640:width<600?844:width<1400?768:900)
 }
 assert.deepEqual(errors,[])
 assert.deepEqual(overflows,[])
}finally{
 if(errors.length)console.error('Browser errors',JSON.stringify(errors.slice(0,10)))
 if(overflows.length)console.error('Layout errors',JSON.stringify(overflows))
 await browser.close()
}
