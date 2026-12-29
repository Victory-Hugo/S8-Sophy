// Real, named-by-index local snapshots only. Do not send data to an external service.
const assert = require("node:assert/strict")
const {execFileSync} = require("node:child_process")
const path = require("node:path")
const {setTimeout: delay} = require("node:timers/promises")

function luminance(rgb) {
  const channels = rgb.match(/[\d.]+/g).map(Number)
  assert.equal(channels.length,3,"menu must have an opaque background")
  return channels.map(n=>n/255).map(c=>c<=.04045?c/12.92:((c+.055)/1.055)**2.4)
    .reduce((v,c,i)=>v+c*[.2126,.7152,.0722][i],0)
}

module.exports = async function test({page,dir,review,btn,nav,tab,screenshot,meta,cli,detail}) {
  const inputs=Array.from({length:7},(_,i)=>path.join(dir,'chain-'+(i+1)+'.log'))
  const ready=async name=>page.locator('#trace[data-tab="'+name+'"][data-ready=true]').waitFor({timeout:45000})
  const row=i=>page.locator('#parameterList .sp-param[data-index="'+i+'"]')
  const pick=async i=>{
    const column=await row(i).getAttribute('data-column')
    await row(i).click()
    await page.waitForFunction(name=>document.querySelector('#traceHeading')?.dataset.column===name,column)
    await ready("estimates")
    return column
  }
  const checks=meta.checks
  await btn("Enter paths")
  await review(inputs)
  await ready("estimates")
  await btn('Toggle properties')
  const inspector=page.getByTestId('inspector')
  await inspector.locator('select[aria-label="Compatibility"]').selectOption('sophy')
  await inspector.locator('select[aria-label="Burn-in unit"]').selectOption('samples')
  await page.getByTestId('burn-in').fill('740')
  await btn('Toggle properties')
  await page.waitForFunction(()=>document.querySelectorAll('#parameterList .sp-param[data-column]').length===77
      && document.querySelectorAll('#parameterList [data-ess]').length>50)
  const column=await pick(1)
  await detail()
  await page.waitForFunction(()=>{
    const r=document.querySelectorAll('#rows td[data-field=retained]')
    return r.length===7 && Array.from(r).every(e=>e.dataset.value==="1261")
  })
  checks.retained=1261*7
  const raw=execFileSync(cli,['trace','--workspace','--column',column,'--panel','trace','--preview-width','4',
     '--burnin-samples','740',...inputs],{windowsHide:true})
  const snap=JSON.parse(raw)[0].workspace.summary
  const summary=()=>page.evaluate(()=>['mean','hpd','essValue','rhatValue'].map(k=>document.getElementById(k).dataset.value))
  const reference=[snap.mean,snap.hpd95,snap.ess,snap.rhat].map(v=>v==null?'Unavailable':Array.isArray(v)?v.join(" – "):String(v))
  assert.deepEqual(await summary(),reference)
  checks.matches_cli=true
  await page.locator('#detail').click()
  checks.menus={}
  for(const theme of ['light','dark']){
    await page.getByLabel('Appearance',{exact:true}).selectOption(theme)
    await page.locator('.sp-app[data-theme='+theme+']').waitFor()
    const select=page.locator('#chain')
    await select.click()
    await page.waitForFunction(()=>document.querySelector('#chain').matches(':open'))
    await delay(150)
    const options=await select.locator('option').evaluateAll(nodes=>nodes.map(e=>{
      const s=getComputedStyle(e)
      return [s.color,s.backgroundColor,e.getBoundingClientRect().width]
    }))
    await screenshot('chain-menu-'+theme)
    assert.equal(options.length,10)
    const contrasts=options.map(([fg,bg,w])=>{
      assert.ok(w>0, "picker not visible")
      const a=luminance(fg),b=luminance(bg)
      return (Math.max(a,b)+.05)/(Math.min(a,b)+.05)
    })
    checks.menus[theme]={options,contrasts}
    assert.ok(Math.min(...contrasts)>=4.5,"insufficient menu contrast")
    await page.keyboard.press('Escape')
    await page.waitForFunction(()=>!document.querySelector('#chain').matches(':open'))
  }
  await btn("Export")
  const dialog=page.getByRole("dialog")
  const format=dialog.locator('select[aria-label="Primary format"]')
  await format.click()
  await page.waitForFunction(()=>document.querySelector('[aria-label="Primary format"]').matches(':open'))
  await screenshot("export-picker")
  const picker=checks.export_picker=await format.evaluate(e=>{
    const field=e.getBoundingClientRect()
    const first=e.options[0].getBoundingClientRect()
    const dialog=e.closest('[role="dialog"]').getBoundingClientRect()
    return {left:first.left-field.left,top:first.top-field.bottom,
      center_x:(dialog.left+dialog.right-innerWidth)/2,
      center_y:(dialog.top+dialog.bottom-innerHeight)/2}
  })
  assert.ok(Math.abs(picker.center_x)<=1 && Math.abs(picker.center_y)<=1)
  assert.ok(Math.abs(picker.left)<=6 && Math.abs(picker.top)<=6,
    'the first export option must touch the format field within border and padding')
  await page.keyboard.press("Escape")
  await page.waitForFunction(()=>!document.querySelector('[aria-label="Primary format"]').matches(':open'))
  assert.ok(await dialog.isVisible())
  await page.keyboard.press("Escape")
  await dialog.waitFor({state:"hidden"})
  checks.escape=true
  // Chromium paints the picker in the top layer. Click the actual choice
  // with the mouse so that a detached or occluded menu cannot pass.
  await btn("Export")
  assert.equal(await format.inputValue(),'json')
  await format.click()
  await page.waitForFunction(()=>document.querySelector('[aria-label="Primary format"]').matches(':open'))
  await delay(350)
  const item=await format.locator('option[value=tsv]').boundingBox()
  assert.ok(item && item.width>0 && item.height>0)
  await page.mouse.click(item.x+item.width/2,item.y+item.height/2)
  await page.waitForFunction(()=>!document.querySelector('[aria-label="Primary format"]').matches(':open'))
  picker.selected=await format.inputValue()
  assert.equal(picker.selected,'tsv')
  await page.keyboard.press("Escape")
  await dialog.waitFor({state:"hidden"})
  // Observe real CSS transition and animation events, including pseudo-elements.
  await page.evaluate(()=>{
    window.__entry=[]
    for(const type of ['transitionrun','animationstart']){
      document.addEventListener(type,e=>{
        if(e.animationName==="sophy-heading-in" || e.target.closest('[role=tab]') && e.pseudoElement==='::after')
          window.__entry.push([e.type,e.animationName||e.propertyName,e.pseudoElement])
      })
    }
  })
  const a=await row(1).boundingBox(), b=await row(4).boundingBox()
  await page.mouse.move(a.x+30,a.y+a.height/2)
  await page.mouse.down()
  await page.mouse.move(b.x+30,b.y+b.height/2,{steps:18})
  const chosen=()=>page.locator('#parameterList .sp-param[aria-selected=true]').evaluateAll(nodes=>nodes.map(e=>+e.dataset.index))
  assert.deepEqual(await chosen(),[1,2,3,4])
  assert.equal(await page.locator('#estimateComparison').count(),0)
  await page.mouse.up()
  await page.locator('#estimateComparison tr[data-column]').nth(3).waitFor()
  await screenshot('compare')
  assert.deepEqual(await page.evaluate(()=>window.__entry),[])
  for(const key of ["marginal","joint","trace","estimates"]){
    await tab(key)
    await ready(key)
    if(key==="marginal")await page.locator('.tracer-panel').first().waitFor()
    if(key==="joint")await page.waitForFunction(()=>document.querySelectorAll('.tracer-matrix td[data-r]').length===16)
    assert.deepEqual(await chosen(),[1,2,3,4])
    await screenshot(key)
  }
  checks.seven_chain_selection=true
  await pick(1)
  await nav("Combine")
  await page.locator('[data-tool=Combine]').waitFor()
  await delay(300)
  await nav("Traces")
  await ready("estimates")
  await delay(300)
  assert.deepEqual(await summary(),reference)
  checks.motion=await page.evaluate(()=>({events:window.__entry,reduced:matchMedia('(prefers-reduced-motion: reduce)').matches}))
  if(!checks.motion.reduced) {
    assert.ok(checks.motion.events.some(e=>e[1]==='sophy-heading-in'))
    assert.ok(checks.motion.events.some(e=>e[2]==='::after'))
  }
  console.log('Windows verified 7x1261 rows, palettes, motion, drag and correlation')
}
