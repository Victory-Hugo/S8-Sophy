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
const desktop = path.join(base, 'sophy-desktop.exe')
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
const remote = process.argv[4] ? path.resolve(process.argv[4]) : null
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
  const field=(key,x)=>page.waitForFunction(([k,v])=>
    Array.from(document.querySelectorAll('[data-field="'+k+'"]')).some(cell=>cell.title===String(v)),[key,x])
  const inputs=['stats10.log','stats20.log'].map(n=>path.resolve('tests','fixtures','inputs',n))
  await btn('Enter paths')
  await page.getByLabel('File paths').fill(inputs.join('\n'))
  await btn('Import')
  for (const burn of [10,20,0]) {
    if (burn!==10) await page.getByTestId('burn-in').fill(String(burn))
    await field('count',20-20*burn/100)
    await page.locator('[data-testid=plot] canvas').first().waitFor()
    const rows=await page.locator('tbody tr').evaluateAll(nodes=>nodes.map(tr=>Object.fromEntries(
      [...tr.querySelectorAll('td[data-field]')].map(cell=>[cell.dataset.field,cell.title]))))
    const exp=JSON.parse(execFileSync(cli,['trace','--column','x','--panel','trace',
      '--preview-width','1200','--burnin-percent',String(burn),...inputs],{windowsHide:true}))
    assert.equal(rows.length,2)
    for (const [i,row] of rows.entries()) {
      for(const key of ['count','ess','first_state','last_state','mean','median','hpd95']) {
        const value=exp[i][key]
        assert.equal(row[key],Array.isArray(value)?value.join(' – '):String(value),key+' row '+i)
      }
    }
    meta.checks[burn]=exp.map(q=>({count:q.count,ess:q.ess,hpd95:q.hpd95}))
    if (burn===20) await screenshot('traces')
  }
  await btn('Dark theme')
  await btn('Toggle properties')
  await screenshot('dark')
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
    const nav=label=>page.getByRole('navigation').getByRole('button',{name:label,exact:true}).click()
    await nav('Settings')
    await page.getByPlaceholder('Alias or user@host').fill('sophy-test@isolated')
    await page.getByLabel('Server executable').fill('sophy')
    await btn('Connect via SSH')
    await page.getByRole('button',{name:'Disconnect',exact:true}).waitFor({timeout:18000})
    await btn('Add files')
    await page.getByLabel('File paths').fill('remote.log')
    await btn('Import')
    await field('count',18)
    await page.getByLabel('Burn-in unit',{exact:true}).selectOption('states')
    await page.getByTestId('burn-in').fill('9007199254741993')
    await field('count',19)
    await field('first_state','9007199254741993')
    await field('mean','10.125')
    await page.locator('[data-testid=plot] canvas').first().waitFor()
    await screenshot('remote-traces')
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
    await field('count',20)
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
  console.error(e.name, String(e.message).split('\n')[0].slice(0,200))
  if (page) await screenshot('failure').catch(()=>{})
}).finally(cleanup)
