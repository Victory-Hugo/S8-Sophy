// Windows-only native acceptance. The executable opens a private, temporary
// WebView2 profile and a process-local loopback debugging port. Windows OpenSSH
// settings, the user's browser and the installed app profile remain untouched.
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const crypto = require('node:crypto')
const assert = require('node:assert/strict')
const { spawn, spawnSync, execFileSync } = require('node:child_process')
const { setTimeout: delay } = require('node:timers/promises')
const { once } = require('node:events')
const { chromium } = require('../apps/desktop/node_modules/playwright-core')
const hash = data => crypto.createHash('sha256').update(data).digest('hex')
const read = p => fs.readFileSync(p)
const base = path.resolve(process.argv[2] || 'bin')
const out = path.resolve(process.argv[3])
const standard = path.join(base, 'sophy-desktop.exe')
const desktop = fs.existsSync(standard) ? standard : path.join(base, 'Sophy-GUI.exe')
const cli = path.join(base, 'sophy.exe')
const acts = ['analyse','trace','combine','annotate','treetrace','demography','monitor']
assert.equal(process.platform,'win32')
fs.mkdirSync(out)
const profile = fs.mkdtempSync(path.join(os.tmpdir(),'sophy-webview2-check-'))
const meta = {status:'FAIL', platform:os.platform(), release:os.release(), arch:os.arch(),
    desktop_sha256:hash(read(desktop)), cli_sha256:hash(read(cli)), checks:{},screens:{}}
const t0 = Date.now()
const data = path.join(profile,'webdata')
// Only the test coordinator supplies a fourth argument. Its sandbox contains
// a newly generated key and pinned host for one Linux loopback session.
const analysis = process.argv[4]==='--analysis'
const real = analysis || process.argv[4]==='--real' ? path.resolve(process.argv[5]) : null
const remote = !real && process.argv[4] ? path.resolve(process.argv[4]) : null
const sshConfig=path.join(profile,'ssh.config')
let child, browser, page

async function screenshot(name) {
  await delay(350)
  const b = await page.screenshot({path:path.join(out,name+'.png')})
  meta.screens[name]=hash(b)
}

async function run() {
  const commands = {}
  for (const act of acts) {
    const config = 'docs/examples/'+act+'.json'
    const raw = execFileSync(cli,[act,'--config',config],{timeout:20000,windowsHide:true})
    const parsed = JSON.parse(raw)
    assert.ok(parsed && typeof parsed==='object')
    if (act==='analyse') {
      assert.equal(parsed[0].median,2)
      assert.deepEqual(parsed[0].hpd95,[1,100])
    }
    commands[act]={config,sha256:hash(raw)}
    fs.writeFileSync(path.join(out,act+'.json'),raw)
  }
  meta.commands = commands
  const start = Date.now()
  child = spawn(desktop,[],{windowsHide:true,stdio:'ignore',env:{
    ...process.env,WEBVIEW2_USER_DATA_FOLDER:data, SOPHY_SSH_CONFIG:sshConfig,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port=0 --remote-debugging-address=127.0.0.1 --disable-background-networking --no-first-run'}})
  child.on('error',e=>{ console.error('WebView2 launch error',e.code) })
  let endpoint
  for (let i=0;i<250;i++) {
    assert.equal(child.exitCode,null,'desktop exited during startup')
    const files=[path.join(data,'EBWebView','DevToolsActivePort'),path.join(data,'DevToolsActivePort')]
    const f=files.find(file=>fs.existsSync(file))
    if (f) {
      const [port,route]=read(f).toString().trim().split(/\r?\n/)
      if (/^\d+$/.test(port) && /^\/devtools\/browser\//.test(route)) {
        endpoint='ws://127.0.0.1:'+port+route
        break
      }
    }
    await delay(80)
  }
  assert.ok(endpoint,'missing WebView2 DevToolsActivePort')
  browser=await chromium.connectOverCDP(endpoint,{timeout:15000})
  meta.engine=browser.version()
  for (let i=0;i<140;i++) {
    page=browser.contexts().flatMap(c=>c.pages()).find(p=>/^https?:\/\/tauri.localhost\//.test(p.url()))
    if (page) break
    await delay(80)
  }
  assert.ok(page,'no local Tauri webview')
  page.setDefaultTimeout(14000)
  await page.getByText('Ready',{exact:true}).waitFor()
  meta.open_ms=Date.now()-start
  await screenshot('dashboard')
  const btn=(text)=>page.getByRole('button',{name:text,exact:true}).click()
  const rpc=request=>page.evaluate(r=>window.__TAURI_INTERNALS__.invoke('rpc',{request:r}),request)
  const nav=screen=>page.locator('nav [data-screen="'+screen+'"]').click()
  const tabs=page.locator('[role=tab][data-tracer-tab]')
  const tab=id=>page.locator('[data-tracer-tab="'+id+'"]').click()
  meta.navigation=await page.locator('nav [data-screen]').evaluateAll(nodes=>nodes.map(n=>n.getAttribute('aria-label')))
  assert.deepEqual(meta.navigation,['LogCombiner','Tracer','TreeAnnotator','LogAnalyzer','Live Monitor','Demography','Settings'])
  const field=(key,x)=>page.waitForFunction(([k,v])=>
    Array.from(document.querySelectorAll('[data-field="'+k+'"]')).some(cell=>
      cell.dataset.value===String(v)||cell.title===String(v)||cell.textContent.trim()===String(v)),[key,x])
  const review=async (files)=>{
    await page.getByLabel('File paths',{exact:true}).fill(files.join('\n'))
    await btn('Import')
    await page.locator('.review-file').nth(files.length-1).waitFor()
    await btn('Import files')
    await page.getByRole('dialog').waitFor({state:'hidden'})
  }
  const loaded=async (count)=>{
    await page.locator('#trace').waitFor()
    if(await page.locator('#trace').getAttribute('data-tab')!=='trace')await tab('trace')
    await field('retained',count)
    await page.locator('#traces svg').first().waitFor()
    await page.waitForFunction(()=>!document.querySelector('[aria-label=Export]').disabled)
  }
  const detail=async()=>{
    if(await page.locator('#detail').getAttribute('aria-expanded')==='false')await page.locator('#detail').click()
  }
  if(real){
    const test = analysis ? require('./windows_analysis.cjs') : require('./windows_review.cjs')
    await test({page,dir:real,review,btn,nav,tab,screenshot,meta,cli,detail})
    meta.status='PASS'
    return
  }
  const inputs=['stats10.log','stats20.log'].map(n=>path.resolve('tests','fixtures','inputs',n))
  await btn('Enter paths')
  await review(inputs)
  await page.locator('#trace[data-tab=estimates][data-ready=true]').waitFor()
  assert.deepEqual(await tabs.allTextContents(),['Estimates','Marginal Density','Joint-Marginal','Trace'])
  assert.equal(await page.locator('#traces').count(),0)
  await screenshot('estimates')
  await tab('marginal')
  await page.locator('#trace[data-tab=marginal][data-ready=true]').waitFor()
  await screenshot('marginal')
  await loaded(18)
  const statistics=()=>page.evaluate(()=>['mean','hpd','essValue','rhatValue'].map(k=>document.getElementById(k).dataset.value))
  const reference=await statistics()
  const layout=page.getByLabel('Chain layout',{exact:true})
  await layout.selectOption('overlay')
  await page.locator('.ice-trace-row[data-overlay=true]').waitFor()
  assert.equal(await page.locator('.ice-trace-row').count(),1)
  const lane=await page.locator('.ice-trace-row').boundingBox()
  const x=p=>lane.x+lane.width*p,y=lane.y+lane.height*.5
  await page.mouse.move(x(.25),y)
  await page.mouse.down()
  await page.mouse.move(x(.76),y,{steps:12})
  await page.mouse.up()
  await page.getByRole('button',{name:'Reset zoom'}).waitFor()
  await page.locator('#trace[data-ready=true] .ice-trace-row[data-overlay=true]').waitFor()
  await loaded(18)
  assert.deepEqual(await statistics(),reference)
  await screenshot('overlay')
  await btn('Reset zoom')
  await layout.selectOption('rows')
  await page.waitForFunction(()=>document.querySelectorAll('.ice-trace-row[data-overlay=false]').length===2)
  await loaded(18)
  assert.deepEqual(await statistics(),reference)
  meta.zoom={overlay:true,rows:2,unchanged:true}
  await detail()
  const cells=()=>page.locator('#rows tr').evaluateAll(nodes=>nodes.map(tr=>Object.fromEntries(
    [...tr.querySelectorAll('td[data-field]')].map(cell=>[cell.dataset.field,cell.dataset.value??cell.textContent.trim()]))))
  for (const burn of [10,20,0]) {
    if(burn!==10)await page.locator('#burn').selectOption(String(burn))
    await loaded(20-20*burn/100)
    const rows=await cells()
    await btn('Sampling')
    const cuts=await cells()
    await page.locator('#more').getByRole('button',{name:'Estimates',exact:true}).click()
    const file=path.join(profile,'snapshot-'+burn+'.json')
    await btn('Export')
    await page.getByLabel('Primary output',{exact:true}).fill(file)
    let metrics
    if(burn===0){
      const dimensions=await page.evaluate(()=>({width:innerWidth,preview:+document.querySelector('#traces').dataset.previewWidth}))
      const resized=dimensions.width>1250?1100:1540
      metrics=await page.context().newCDPSession(page)
      await metrics.send('Emulation.setDeviceMetricsOverride',{width:resized,height:800,deviceScaleFactor:0,mobile:false})
      await page.waitForFunction(w=>innerWidth===w,resized)
      await delay(1100)
      assert.equal(Number(await page.locator('#traces').getAttribute('data-preview-width')),dimensions.preview)
      meta.pinned={width:dimensions.width,preview:dimensions.preview,resized}
    }
    await btn('Write files')
    await page.getByRole('dialog').getByText('Export complete',{exact:true}).waitFor()
    const saved=read(file)
    await btn('Done')
    await loaded(20-20*burn/100)
    const width=JSON.parse(saved)[0].workspace.width
    if(metrics){
      assert.equal(width,meta.pinned.preview)
      await page.waitForFunction(w=>{
        const v=Number(document.querySelector('#traces')?.dataset.previewWidth)
        return v>0 && v!==w
      },width)
      await loaded(20)
      meta.pinned.resumed=Number(await page.locator('#traces').getAttribute('data-preview-width'))
      await metrics.send('Emulation.clearDeviceMetricsOverride')
      await metrics.detach()
    }
    const raw=execFileSync(cli,['trace','--workspace','--column','x','--panel','trace',
      '--preview-width',String(width),'--burnin-percent',String(burn),...inputs],{windowsHide:true})
    if(!saved.equals(raw)){
      let index=0
      while(index<saved.length&&index<raw.length&&saved[index]===raw[index])index++
      const fields=[]
      function compare(a,b,key){
        if(a===b||fields.length>10)return
        if(a&&b&&typeof a==='object'&&typeof b==='object'){
          for (const k of new Set([...Object.keys(a),...Object.keys(b)])) compare(a[k],b[k],key+'.'+k)
        }else fields.push([key,typeof a==='number'?a:typeof a,typeof b==='number'?b:typeof b])
      }
      compare(JSON.parse(saved),JSON.parse(raw),'snapshot')
      console.error('comparison',JSON.stringify({burn,width,gui:saved.length,cli:raw.length,index,diff:[saved[index],raw[index]],fields}))
    }
    assert.ok(saved.equals(raw),'workspace snapshot must equal CLI bytes')
    const exp=JSON.parse(raw)
    assert.equal(rows.length,2)
    for (const [i,row] of rows.entries()) {
      const view={...row,...cuts[i]}
      for(const key of ['count','retained','ess','first_state','last_state','mean','median','hpd95','sd','mcse']) {
        const value=exp[i][key]
        assert.equal(view[key],value==null?'Unavailable':Array.isArray(value)?value.join(' – '):String(value),key+' row '+i)
      }
    }
    meta.checks[burn]={rows:exp.map(q=>({count:q.count,ess:q.ess,hpd95:q.hpd95})),width,sha256:hash(saved),matches_cli:true}
    if (burn===20) await screenshot('traces')
  }
  await page.getByLabel('Appearance',{exact:true}).selectOption('dark')
  await page.locator('.sp-app[data-theme=dark]').waitFor()
  await btn('Toggle properties')
  await page.getByTestId('inspector').waitFor()
  await screenshot('dark')
  await btn('Toggle properties')
  await nav('Monitor')
  await page.locator('#live [data-generation="1"]').first().waitFor()
  await page.locator('#live [data-complete="10"]').waitFor()
  await btn('Pause updates')
  await page.locator('#tasks [data-state="Paused view"]').waitFor()
  await screenshot('live-paused')
  await btn('Resume updates')
  await btn('View traces')
  await loaded(20)
  const task={action:'analyse',inputs:[path.resolve('tests/fixtures/inputs/stats4.log')],
      compat:'beast2',burnin:{samples:0}}
  const job=await rpc({op:'start',mode:'preview',task})
  for(let i=0;i<200;i++){
    const update=await rpc({op:'poll',id:job.id})
    if(update.status==='ready') break
    assert.equal(update.status,'running')
    await delay(30)
  }
  const r=await rpc({op:'page',id:job.id,index:0})
  assert.equal(r.data[0].median,3)
  assert.deepEqual(r.data[0].hpd95,[1,3])
  meta.fx={median:r.data[0].median,hpd95:r.data[0].hpd95}
  if (remote) {
    // Test with an invalid destination first. No old executable can try a
    // real connection if the dedicated configuration is not supported.
    await assert.rejects(rpc({op:'connect',host:'-probe',executable:'sophy'}), /SOPHY_SSH_CONFIG/)
    for (const name of ['identity','known_hosts']) {
      const file=path.join(profile,name)
      fs.writeFileSync(file,read(path.join(remote,name)),{flag:'wx'})
    }
    // Protect just the new disposable test key, even if the temp directory
    // inherits extra read permissions. No system or user SSH settings change.
    const ps=path.join(process.env.SystemRoot,'System32','WindowsPowerShell','v1.0','powershell.exe')
    const protect=spawnSync(ps,['-NoProfile','-NonInteractive','-Command', [
      "$ErrorActionPreference='Stop'",
      "$path=$env:SOPHY_TEST_KEY",
      "$me=[System.Security.Principal.WindowsIdentity]::GetCurrent().User",
      "$acl=Get-Acl -LiteralPath $path",
      "$acl.SetAccessRuleProtection($true,$false)",
      "$acl.SetOwner($me)",
      "$acl.SetAccessRule([System.Security.AccessControl.FileSystemAccessRule]::new($me,'FullControl','Allow'))",
      "Set-Acl -LiteralPath $path -AclObject $acl"
    ].join(';')],{env:{...process.env,SOPHY_TEST_KEY:path.join(profile,'identity')},windowsHide:true,timeout:8000})
    assert.equal(protect.status,0,'failed to make test identity owner-only')
    const template=read(path.join(remote,'config.in')).toString()
    assert.ok(template.includes('127.0.0.1') && template.includes('SOPHY_TEMP_PATH'))
    const config=template.replaceAll('C:/SOPHY_TEMP_PATH',profile.split(path.sep).join('/'))
    fs.writeFileSync(sshConfig,config,{flag:'wx'})
    await nav('Settings')
    await page.getByPlaceholder('Alias or user@host').fill('sophy-test@isolated')
    await page.getByLabel('Server executable').fill('sophy')
    await btn('Connect via SSH')
    await page.getByRole('button',{name:'Disconnect',exact:true}).waitFor({timeout:18000})
    const header=await rpc({op:'columns',task:{action:'trace',inputs:['remote.log']},search:'sig'})
    assert.deepEqual(header.names,['signal'])
    await nav('Traces')
    await btn('Add files')
    await review(['remote.log'])
    await loaded(18)
    await detail()
    await btn('Toggle properties')
    await page.getByLabel('Burn-in unit',{exact:true}).selectOption('states')
    await page.getByTestId('burn-in').fill('9007199254741993')
    await loaded(19)
    await field('mean','10.125')
    await btn('Toggle properties')
    await btn('Sampling')
    await field('count',19)
    await field('first_state','9007199254741993')
    await page.locator('#more').getByRole('button',{name:'Estimates',exact:true}).click()
    await screenshot('remote-traces')
    await nav('Monitor')
    await page.locator('#live [data-complete="20"]').waitFor()
    assert.equal(await page.locator('#live [data-cutoff]').getAttribute('data-cutoff'),'9007199254759993')
    await screenshot('remote-monitor')
    await nav('Combine')
    await field('first_state','9007199254741993')
    await btn('Export')
    await page.getByLabel('Primary output',{exact:true}).fill('remote-output.log')
    await btn('Write files')
    await page.getByRole('dialog').getByText('Export complete',{exact:true}).waitFor()
    await btn('Done')
    await nav('Settings')
    await btn('Disconnect')
    await page.getByRole('button',{name:'Connect via SSH'}).waitFor()
    await nav('Traces')
    await loaded(20)
    await btn('Toggle properties')
    await page.locator('.source').nth(1).waitFor()
    assert.equal(await page.locator('.source').count(),2)
    assert.ok(!fs.existsSync('remote-output.log'))
    meta.remote={connected:true, first_state:'9007199254741993', count:19,
      mean:10.125, local_workspace_restored:true, disconnected:true}
  }
  meta.status='PASS'
}

async function cleanup() {
  try {
    if (browser) await browser.close()
    if(child && child.exitCode===null) {
      const closed=once(child,'exit')
      const ps=path.join(process.env.SystemRoot,'System32','WindowsPowerShell','v1.0','powershell.exe')
      spawnSync(ps,['-NoProfile','-NonInteractive','-Command',
        '(Get-Process -Id '+child.pid+').CloseMainWindow()'],{windowsHide:true,timeout:5000})
      await Promise.race([closed,delay(4000)])
      if(child.exitCode===null) {child.kill();await closed;meta.forced_close=true}
      meta.exit=child.exitCode
    }
  } finally {
    await delay(400)
    try {fs.rmSync(profile,{recursive:true,force:true,maxRetries:15,retryDelay:130})}
    catch (e) {meta.cleanup=e.code;meta.status='FAIL';process.exitCode=1}
    meta.wall_ms=Date.now()-t0
    fs.writeFileSync(path.join(out,'summary.json'),JSON.stringify(meta,null,2)+'\n')
    console.log('Windows native',meta.status,meta.engine,meta.open_ms,'ms')
  }
}

run().catch(async e=>{
  process.exitCode=1
  console.error(e.name, String(e.message).split('\n')[0].slice(0,140), e.stack?.match(/windows_(?:desktop|review|analysis)[.]cjs:[0-9]+:[0-9]+/)?.[0])
  if(page)console.error('Windows stage',await page.evaluate(()=>[document.querySelector('nav [aria-current]')?.getAttribute('aria-label'),document.querySelector('[role=dialog]')?.querySelector('h2')?.textContent,[...document.querySelectorAll('button')].filter(b=>!b.disabled).length]).catch(()=>null))
  if (page) await screenshot('failure').catch(()=>{})
}).finally(cleanup)
