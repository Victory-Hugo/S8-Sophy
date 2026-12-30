// Functional check of the shipping WebView. Reuse the isolated child process
// in windows_desktop.cjs and compare the actual displayed rows with the CLI.
const assert = require("node:assert/strict")
const {execFileSync} = require("node:child_process")
const path = require("node:path")
const {createHash} = require("node:crypto")

module.exports = async ({page,dir,review,btn,nav,tab,screenshot,meta,cli,detail}) => {
  const fields = name => page.getByLabel(name,{exact:true})
  const dialog = page.getByRole("dialog")
  const checks = meta.checks
  const real = path.join(dir,"chain-1.log")
  const history = path.join(dir,"history.log")
  const trees = path.join(dir,"history.trees")
  const cats = path.join(dir,"categories.log")
  const trace = () => page.locator('#trace[data-tab=estimates][data-ready=true]').waitFor()
  const cliRows = (cmd,file,args) => JSON.parse(execFileSync(cli,
    [cmd,"--burnin-percent","10",...args,file],{windowsHide:true,maxBuffer: 8*1024*1024, timeout:20000}))
  const menu = async () => {
    await btn("Analysis")
    await page.locator(".analysis-menu").waitFor()
  }
  const choose = async id => {
    if (!await page.locator(".analysis-menu").isVisible()) await menu()
    await page.locator('[data-analysis="'+id+'"]').click()
    if (id!=="openTemporal") await dialog.waitFor()
  }
  const reset = async (log) => {
    await page.keyboard.press("Control+n")
    await btn("Create project")
    await btn("Enter paths")
    await review([log])
    await trace()
  }
  const readyRows = async models => {
    await page.waitForFunction(names => {
      const cells = Array.from(document.querySelectorAll('table[aria-label=History] td[data-field=model]'))
      return names.length === cells.length && cells.every((c,i)=>c.textContent.trim()===names[i])
    },models)
    await page.getByTestId("plot").first().waitFor()
  }
  const verify = async (key,log,models,args) => {
    await readyRows(models)
    const ref=cliRows("demography",log,args)
    await btn("Inspect original result")
    const value = JSON.parse(await page.locator(".source-code").innerText())
    await btn("Inspect original result")
    assert.equal(value.length,ref.length)
    let points=0
    for(let i=0;i<value.length;i++){
      for (const field of ["model","chain","unit","grid","mapping","root","retained","removed","first_state","last_state","points"]) {
        assert.deepEqual(value[i][field],ref[i][field],key+" / "+field)
      }
      points+=value[i].points.length
    }
    checks[key]={models,points,all_grid_fields_equal:true,
      sha256:createHash('sha256').update(JSON.stringify(value.map(s=>s.points))).digest('hex')}
    return value
  }
  const col = name => page.locator('#parameterList .sp-param[data-column="'+name+'"]')
  const select = async name => {
    await col(name).click()
    await page.waitForFunction(n=>document.querySelector("#traceHeading")?.dataset.column===n,name)
    await trace()
  }
  const values = async row => {
    const v=row.workspace.summary
    const exact=[v.mean,v.hpd95,v.ess].map(x=>x==null?"Unavailable":Array.isArray(x)?x.join(" – "):String(x))
    await page.waitForFunction(v=>["mean","hpd","essValue"].every((id,i)=>document.getElementById(id)?.dataset.value===v[i]),exact)
    await detail()
    await page.waitForFunction(n=>document.querySelector('#rows [data-field=retained]')?.dataset.value===String(n),row.retained)
  }
  const summary = (file,name,expr) => cliRows("trace",file,
    ["--workspace","--column",name,"--panel","trace","--preview-width","4",...(expr?["--filter",expr]:[])])[0]
  await nav("Traces")
  // A user may prefer a narrow laptop display. Check the trigger, list and
  // all ten real menu items in the smallest advertised client area.
  const dimensions=await page.context().newCDPSession(page)
  await dimensions.send("Emulation.setDeviceMetricsOverride",{width:800,height:550,deviceScaleFactor:1,mobile:false})
  await menu()
  const items = page.locator(".analysis-menu [role=menuitem]")
  const ids = await items.evaluateAll(nodes=>nodes.map(x=>x.dataset.analysis))
  assert.deepEqual(ids,["demographic","skyline","skyride","skygrid","lineages","createTemporal","appendDemographic","appendSkyline","appendDensity","conditional"])
  assert.equal(await page.locator(".analysis-menu [role=menuitem][data-disabled]").count(),10)
  const visible=await items.evaluateAll(nodes=>nodes.every(el=>{
    const rect=el.getBoundingClientRect()
    return rect.bottom<=innerHeight && rect.left>=0 && rect.right<=innerWidth && rect.top>=0
  }))
  assert.ok(visible,"menu items exceed the minimum window size")
  checks.minimum_window=true
  checks.order=ids
  await page.keyboard.press("Escape")
  await dimensions.send("Emulation.clearDeviceMetricsOverride")
  await dimensions.detach()
  await btn("Sophy home")
  await btn("Enter paths")
  await review([real])
  await trace()
  await select("numMuts")
  for(const theme of ["light","dark"]){
    await fields("Appearance").selectOption(theme)
    await menu()
    assert.equal(await page.locator(".analysis-menu [role=menuitem][data-disabled]").count(),3)
    await screenshot("analysis-"+theme)
    await page.keyboard.press("Escape")
  }
  const raw=summary(real,"numMuts")
  const lo=String(raw.q1),hi=String(raw.q3)
  const filtered=summary(real,"numMuts","numMuts="+lo+".."+hi)
  assert.ok(filtered.retained>0 && filtered.retained<raw.retained)
  await choose("conditional")
  await fields("Lower bound").fill(lo)
  await fields("Upper bound").fill(hi)
  await screenshot("conditional")
  await btn("Apply Filter Changes")
  await values(filtered)
  await screenshot("filtered")
  await tab("marginal")
  await page.locator('#trace[data-tab=marginal][data-ready=true]').waitFor()
  await tab("estimates")
  await values(filtered)
  await choose("conditional")
  assert.equal(await fields("Lower bound").inputValue(),lo)
  await btn("Remove All Filters")
  await values(raw)
  checks.real_filter={before:raw.retained,after:filtered.retained,restored:true,summary_matches_cli:true}
  const waitHints=()=>page.waitForFunction(()=>document.querySelectorAll(".binding-origin").length===3)
  const manual=fields("Use manual range for bins")
  const min=fields("Minimum time"),max=fields("Maximum time")
  const height=fields("Maximum time from root height")
  const reconstruct=dialog.getByRole("button",{name:"Reconstruct",exact:true})
  const defaults={
    "Bind skygrid-populations":"skygrid.logPopSize",
    "Bind cutoff":"skygrid.cutOff",
    "Bind root-height":"rootHeight",
    "Maximum time from root height":"upper",
    "Reconstruction method":"tracer","Time grid":"SkyGrid knots from log",
    "Time direction":"","Age of youngest tip":"0.0"
  }
  for(const theme of ["dark","light"]) {
    await fields("Appearance").selectOption(theme)
    await choose("skygrid")
    await waitHints()
    for(const [label,val] of Object.entries(defaults)) assert.equal(await fields(label).inputValue(),val,label)
    assert.equal(await height.locator("option:checked").innerText(),"Upper 95% HPD")
    assert.ok(!await manual.isChecked() && await min.isDisabled() && await max.isDisabled())
    await screenshot("skygrid-defaults-"+theme)
    if(theme==="dark") await btn("Cancel")
  }
  await btn("Reconstruct")
  const [result]=await verify("real_skygrid_default",real,["skygrid"],["--compat","tracer","--model","skygrid"])
  assert.equal(result.compat,"tracer")
  assert.equal(result.preview[0].axis.log,true)
  assert.ok(await fields("Solid interval").isChecked())
  assert.equal(result.grid.max_height,result.root.hpd95[1])
  assert.notEqual(result.grid.max_height,result.root.median)
  assert.equal(result.grid.bins,100)
  checks.skygrid_defaults={...defaults,manual:false,root_upper:true}
  await screenshot("skygrid-default-result")
  await choose("skygrid")
  await waitHints()
  await fields("Reconstruction method").selectOption("sophy")
  assert.equal(await fields("Number of bins").inputValue(),"100")
  await btn("Reconstruct")
  const [native]=await verify("real_skygrid_equal_bins",real,["skygrid"],["--model","skygrid"])
  assert.equal(native.points.length,100)
  assert.ok(await fields("95% interval").isChecked())
  assert.equal(native.grid.max_height,native.root.hpd95[1])
  await choose("skygrid")
  await waitHints()
  assert.equal(await fields("Reconstruction method").inputValue(),"sophy")
  await manual.check()
  assert.ok(await min.isEnabled() && await max.isEnabled() && await reconstruct.isDisabled())
  await min.fill("0")
  await max.fill("0")
  assert.ok(await reconstruct.isDisabled())
  await max.fill("8")
  await height.selectOption("median")
  await fields("Number of bins").fill("23")
  await screenshot("skygrid-manual")
  await btn("Reconstruct")
  await verify("real_skygrid_manual",real,["skygrid"],["--model","skygrid","--time-range","0..8","--max-height","median","--bins","23"])
  await choose("skygrid")
  await waitHints()
  assert.ok(await manual.isChecked() && await min.isEnabled() && await max.isEnabled())
  assert.equal(await max.inputValue(),"8")
  assert.equal(await height.inputValue(),"median")
  await manual.uncheck()
  assert.ok(await min.isDisabled() && await max.isDisabled())
  await height.selectOption("upper")
  await fields("Number of bins").fill("25")
  await manual.check()
  assert.equal(await max.inputValue(),"8")
  await manual.uncheck()
  await screenshot("skygrid-controls")
  await btn("Reconstruct")
  await verify("real_skygrid",real,["skygrid"],["--model","skygrid","--bins","25"])
  await screenshot("skygrid")
  await nav("Traces")
  await values(raw)
  await reset(history)
  for (const [id,name] of [["demographic","constant"],["skyline","skyline"],["skyride","skyride"],["lineages","lineages"]]) {
    await choose(id)
    const args=["--model",name,"--bins","21"]
    if (name!=="constant") {
      assert.equal(await page.getByRole("button",{name:"Reconstruct"}).isDisabled(),true)
      await dialog.locator('[data-option=trees] input').fill(trees)
      args.push("--trees",trees)
    } else {
      assert.equal(await fields("Demographic model").locator("option").count(),16)
      await fields("Bind n0").focus()
      await dialog.getByRole("button",{name:"n0",exact:true}).click()
      assert.equal(await fields("Bind n0").inputValue(),"n0")
      args.push("--map","n0=n0")
    }
    await fields("Number of bins").fill("21")
    await btn("Reconstruct")
    await verify("fixture_"+name,history,[name],args)
    await nav("Traces")
    await trace()
  }
  await choose("createTemporal")
  await fields("Title").fill("Population and event times")
  await fields("Number of bins").fill("21")
  await fields("Minimum time").fill("0")
  await fields("Maximum time").fill("8")
  await screenshot("time-grid")
  await btn("Create analysis")
  await page.locator(".temporal-start").waitFor()
  assert.ok(await page.getByRole("button",{name:"Export",exact:true}).isDisabled())
  await menu()
  assert.equal(await page.locator('[data-analysis=createTemporal][data-disabled]').count(),1)
  await screenshot("temporal-add")
  await choose("appendDemographic")
  await btn("Add curve")
  await readyRows(["constant"])
  await nav("Traces")
  await choose("appendSkyline")
  await dialog.locator('[data-option=trees] input').fill(trees)
  await btn("Add curve")
  await readyRows(["constant","skyline"])
  await choose("appendDensity")
  await fields("Bind density-column").focus()
  await dialog.getByRole("button",{name:"transition",exact:true}).click()
  await btn("Add curve")
  const names=["constant","skyline","time-density"]
  await verify("fixture_temporal",history,names,["--model","temporal","--overlay",names.join(","),
    "--bins","21","--time-range","0..8","--trees",trees,"--density-column","transition"])
  await screenshot("temporal-result")
  await choose("appendDensity")
  assert.equal(await fields("Bind density-column").inputValue(),"")
  await fields("Bind density-column").fill("transition2")
  await btn("Add curve")
  await readyRows([...names,"time-density #2"])
  await choose("appendDemographic")
  await fields("Bind n0").fill("ancestral")
  await btn("Add curve")
  const layers=[{model:"constant"},{model:"skyline"},{model:"time-density","density-column":"transition"},
    {model:"time-density","density-column":"transition2"},{model:"constant",map:"n0=ancestral"}]
  const repeat=[...names,"time-density #2","constant #2"]
  const variant = list=>["--model","temporal","--overlay",JSON.stringify(list),"--bins","21",
    "--time-range","0..8","--trees",trees]
  await verify("repeated_models",history,repeat,variant(layers))
  await btn("Manage curves")
  await screenshot("manage-curves")
  await btn("Edit curve 4")
  assert.equal(await fields("Bind density-column").inputValue(),"transition2")
  await fields("Bind density-column").fill("spikeTime")
  await btn("Update curve")
  layers[3]["density-column"]="spikeTime"
  await verify("independent_edit",history,repeat,variant(layers))
  await btn("Manage curves")
  await btn("Move curve 5 up")
  await btn("Remove curve 5")
  await btn("Apply changes")
  await verify("moved_curve",history,[...names,"constant #2"],variant([layers[0],layers[1],layers[2],layers[4]]))
  await btn("Manage curves")
  await btn("Remove curve 4")
  await btn("Apply changes")
  await readyRows(names)
  await nav("Traces")
  await trace()
  await choose("openTemporal")
  await readyRows(names)
  await choose("closeTemporal")
  await btn("Close analysis")
  await trace()
  await menu()
  assert.equal(await page.locator("[data-analysis=createTemporal][data-disabled]").count(),0)
  await page.keyboard.press("Escape")
  checks.session_reopened=true
  await reset(cats)
  await select("category")
  await choose("conditional")
  await dialog.getByText("blue",{exact:true}).first().click()
  await dialog.getByText("red",{exact:true}).first().click()
  await dialog.locator('[data-condition-column=integer]').click()
  await fields("Lower bound").fill("1")
  await fields("Upper bound").fill("2")
  await btn("Apply Filter Changes")
  await select("theta")
  await values(summary(cats,"theta","category=red|blue;integer=1..2"))
  checks.category_and_range=true
  // Use a reload in the private profile only. Startup motion is opt-out
  // both inside the app and via system reduced-motion preferences.
  await page.evaluate(()=>{localStorage.setItem("sophy.ui.motion","off");localStorage.setItem("sophy.ui.theme","light")})
  await page.reload()
  await page.locator('.sp-app[data-theme=light][data-motion=off]').waitFor()
  await page.locator('#sophy-launch').waitFor({state:'detached'})
  await page.evaluate(()=>localStorage.setItem("sophy.ui.motion","on"))
  await page.emulateMedia({reducedMotion:"reduce"})
  await page.reload()
  await page.locator(".sp-home").waitFor()
  await page.locator('#sophy-launch').waitFor({state:'detached'})
  checks.motion_preferences=true
}
