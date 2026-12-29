// Runs through windows_desktop.cjs in a private WebView2 profile. This
// observer neither draws into the application nor changes the animation clock.
const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const fs = require('node:fs/promises')
const path = require('node:path')
const { setTimeout: wait } = require('node:timers/promises')

const directory = path.resolve(process.argv[3])
const sha = (data) => createHash('sha256').update(data).digest('hex')

// Time in the document and compositor use the same epoch. Capture the
// trusted pointer events in the page, before application click handlers.
function observe(el) {
  const control = el.closest('label') || el
  const bounds = (area) => {
    const { x, y, width, height } = area.getBoundingClientRect()
    return { x, y, width, height }
  }
  const abort = new AbortController()
  const events = []
  const now = () => performance.timeOrigin + performance.now()
  const record = (e) => {
    const inside = control.contains(e.target)
    if (e.type.startsWith('pointer') || e.type === 'click' || e.key === 'Escape') {
      events.push({
        type: e.type,
        at: now(),
        inputAt: performance.timeOrigin + e.timeStamp,
        inside,
        trusted: e.isTrusted,
      })
      if (inside && e.type === 'click')
        requestAnimationFrame(() =>
          events.push({
            type: 'after-click',
            at: now(),
            durations: control
              .getAnimations({ subtree: true })
              .map((a) => a.effect?.getComputedTiming().duration),
          }),
        )
    } else if (inside) {
      events.push({
        type: e.type,
        at: now(),
        pseudo: e.pseudoElement,
        durations: control
          .getAnimations({ subtree: true })
          .map((a) => a.effect?.getComputedTiming().duration),
      })
    }
  }
  for (const type of [
    'pointerdown',
    'pointerup',
    'click',
    'keydown',
    'keyup',
    'transitionrun',
    'animationstart',
  ])
    document.addEventListener(type, record, { capture: true, signal: abort.signal, passive: true })
  window.__finishClickProbe = () => {
    abort.abort()
    delete window.__finishClickProbe
    const options = [...control.querySelectorAll('option')]
      .map(bounds)
      .filter((b) => b.width > 0 && b.height > 0)
    let menu
    if (options.length) {
      const x = Math.min(...options.map((o) => o.x)),
        y = Math.min(...options.map((o) => o.y))
      menu = {
        x,
        y,
        width: Math.max(...options.map((o) => o.x + o.width)) - x,
        height: Math.max(...options.map((o) => o.y + o.height)) - y,
      }
    }
    return { events, menu, finalBox: bounds(control) }
  }
  return bounds(control)
}

async function record(page, mode, ready) {
  assert.equal(new URL(page.url()).hostname, 'tauri.localhost')
  const session = await page.context().newCDPSession(page)
  const viewport = await page.evaluate(() => ({
    width: innerWidth,
    height: innerHeight,
    dpr: devicePixelRatio,
    reduce: matchMedia('(prefers-reduced-motion: reduce)').matches,
    setting: document.querySelector('.sp-app').dataset.motion,
    theme: document.querySelector('.sp-app').dataset.theme,
    focused: document.hasFocus(),
    visibility: document.visibilityState,
  }))
  assert.equal(viewport.visibility, 'visible')
  assert.equal(viewport.setting, mode === 'off' ? 'off' : 'on')
  assert.equal(viewport.reduce, mode === 'system')
  // On high-DPI displays the raw WebView2 surface can exceed 2 MP.
  // Limit PNG bandwidth, not the application's viewport or frame cadence.
  const width = Math.min(1080, Math.round(viewport.width * viewport.dpr))
  const height = Math.round((width * viewport.height) / viewport.width)
  const start = () =>
    session.send('Page.startScreencast', {
      format: 'png',
      everyNthFrame: 1,
      maxWidth: width,
      maxHeight: height,
    })
  const actions = [],
    frames = [],
    images = []
  let bytes = 0,
    error,
    next
  const add = (image, kind, at) => {
    assert.ok(Number.isFinite(at) && at > 1e12, 'compositor timestamp missing')
    const png = Buffer.from(image, 'base64')
    bytes += png.length
    assert.ok(bytes < 256 * 1024 * 1024 && frames.length < 650, 'capture budget exceeded')
    const file = String(frames.length).padStart(4, '0') + '.png'
    frames.push({ file, at, kind })
    images.push(png)
    return file
  }
  // The direct screenshot API and screencast use different scaling kernels.
  // Restart only between interactions to get a fresh idle compositor frame
  // with precisely the same pixel sampling as all intermediate frames.
  const still = async (kind) => {
    await session.send('Page.stopScreencast')
    if (error) throw error
    const image = new Promise((resolve) => {
      next = { resolve, kind }
    })
    await start()
    const file = await Promise.race([image, wait(1800).then(() => null)])
    if (error) throw error
    assert.ok(file, 'missing anchor compositor frame ' + kind)
    return file
  }
  session.on('Page.screencastFrame', ({ data, metadata, sessionId }) => {
    // Do not wait for PNG decoding or file I/O before acknowledging a frame.
    session.send('Page.screencastFrameAck', { sessionId }).catch((e) => {
      error ??= e
    })
    if (!error)
      try {
        const file = add(data, next?.kind || 'surface', metadata.timestamp * 1000)
        next?.resolve(file)
        next = undefined
      } catch (e) {
        error = e
      }
  })
  async function click(name, selector, after) {
    const target = page.locator(selector)
    const escape = name === 'picker-close'
    if (!escape) {
      await target.hover()
      await wait(390)
    }
    const box = await target.evaluate(observe)
    const before = await still('before')
    // Ordinary clicks and the native picker use their real dispatch paths.
    // Base-select can open on down, so release early enough to see it unfold.
    // WebView2 may consume Escape inside the native picker before delivering
    // keydown to the document. Bound that operation with the CDP dispatch
    // and acknowledgement times and verify the actual :open state change.
    let keyboard, heldOpacity
    if (escape) {
      const sent = performance.timeOrigin + performance.now()
      await page.keyboard.press('Escape')
      keyboard = { sent, ack: performance.timeOrigin + performance.now() }
    } else {
      const checkHold = mode !== 'on' && !name.startsWith('quick-') && name !== 'picker'
      const opacity = () => target.evaluate((el) => getComputedStyle(el).opacity)
      const idleOpacity = checkHold ? await opacity() : undefined
      await page.mouse.down()
      if (!name.startsWith('quick-')) await wait(name === 'picker' ? 60 : 125)
      if (checkHold) heldOpacity = await opacity()
      await page.mouse.up()
      // A single :active frame can reach the compositor after release even
      // with zero CSS transition duration. Also check the held state itself.
      if (checkHold) assert.equal(heldOpacity, idleOpacity, mode + ' dimmed ' + name)
    }
    await after()
    await wait(500)
    const stable = await still('stable')
    await wait(105)
    const end = await still('end')
    const info = await page.evaluate(() => window.__finishClickProbe())
    if (!escape) {
      const down = info.events.find((e) => e.type === 'pointerdown')
      const up = info.events.find((e) => e.type === 'pointerup')
      assert.ok(
        down?.trusted && down.inside && up?.trusted && down.at < up.at,
        'missing trusted input ' + name,
      )
    }
    if (name === 'picker') assert.ok(info.menu?.width, 'no visible picker options')
    if (escape) info.menu = actions.at(-1).menu
    actions.push({ name, box, before, stable, end, keyboard, heldOpacity, ...info })
    if (error) throw error
  }
  await start()
  const folder = path.join(directory, mode)
  try {
    await click('logcombiner', 'nav [data-screen=Combine]', () =>
      page.locator('[data-tool=Combine]').waitFor(),
    )
    await click('tracer', 'nav [data-screen=Traces]', () => ready('estimates'))
    await click('quick-logcombiner', 'nav [data-screen=Combine]', () =>
      page.locator('[data-tool=Combine]').waitFor(),
    )
    await click('quick-tracer', 'nav [data-screen=Traces]', () => ready('estimates'))
    await click('trace', '[data-tracer-tab=trace]', () => ready('trace'))
    await click('estimates', '[data-tracer-tab=estimates]', () => ready('estimates'))
    await click('detail', '#detail', () => page.locator('#detail[aria-expanded=true]').waitFor())
    await click('quick-detail', '#detail', () => page.locator('#detail[aria-expanded=false]').waitFor())
    await click('quick-trace', '[data-tracer-tab=trace]', () => ready('trace'))
    await click('quick-estimates', '[data-tracer-tab=estimates]', () => ready('estimates'))
    await click('picker', '#chain', () =>
      page.waitForFunction(() => document.querySelector('#chain').matches(':open')),
    )
    await click('picker-close', '#chain', () =>
      page.waitForFunction(() => !document.querySelector('#chain').matches(':open')),
    )
    assert.ok(
      frames.some((f) => f.kind === 'surface'),
      'WebView2 did not send compositor frames',
    )
  } finally {
    await session.send('Page.stopScreencast')
    await session.detach()
    // Preserve all sampled pixels even on an assertion failure. Flush them
    // only after capture, one bounded mode at a time.
    await fs.mkdir(folder)
    for (let i = 0; i < frames.length; i++) {
      frames[i].sha256 = sha(images[i])
      await fs.writeFile(path.join(folder, frames[i].file), images[i], { flag: 'wx' })
    }
    images.length = 0
    await fs.writeFile(
      path.join(folder, 'capture.json'),
      JSON.stringify({ mode, viewport, actions, frames }, null, 2) + '\n',
      { flag: 'wx' },
    )
  }
  if (error) throw error
  await page.locator('#detail[aria-expanded=false]').waitFor()
  return { viewport, actions: actions.length, frames: frames.length, bytes }
}

module.exports = async ({ page, dir, review, btn, tab, nav, detail, meta }) => {
  const inputs = Array.from({ length: 7 }, (_, i) => path.join(dir, 'chain-' + (i + 1) + '.log'))
  const ready = (name) =>
    page.locator('#trace[data-tab="' + name + '"][data-ready=true]').waitFor({ timeout: 45000 })
  await btn('Enter paths')
  await review(inputs)
  await ready('estimates')
  await page.getByLabel('Appearance', { exact: true }).selectOption('dark')
  await btn('Toggle properties')
  const inspector = page.getByTestId('inspector')
  await inspector.locator('select[aria-label=Compatibility]').selectOption('sophy')
  await inspector.locator('select[aria-label="Burn-in unit"]').selectOption('samples')
  await page.getByTestId('burn-in').fill('740')
  await btn('Toggle properties')
  await page.waitForFunction(
    () =>
      document.querySelectorAll('#parameterList .sp-param[data-column]').length === 77 &&
      document.querySelectorAll('#parameterList [data-ess]').length > 50,
  )
  await page.locator('#parameterList .sp-param[data-index="1"]').click()
  await ready('estimates')
  await detail()
  await page.waitForFunction(() => {
    const cells = [...document.querySelectorAll('#rows td[data-field=retained]')]
    return cells.length === 7 && cells.every((e) => e.dataset.value === '1261')
  })
  meta.checks.retained = 8827
  await page.locator('#detail').click()
  // Warm the actual views once. All modes use the same files and selections.
  await tab('trace')
  await ready('trace')
  await tab('estimates')
  await ready('estimates')
  await nav('Combine')
  await page.locator('[data-tool=Combine]').waitFor()
  await nav('Traces')
  await ready('estimates')
  meta.checks.nativeReduced = await page.evaluate(
    () => matchMedia('(prefers-reduced-motion: reduce)').matches,
  )
  for (const mode of ['on', 'off', 'system']) {
    await btn('View settings')
    await page.getByRole('checkbox', { name: 'Reduce motion', exact: true }).setChecked(mode === 'off')
    await btn('Close settings')
    // CSS media emulation is confined to this WebView2 session. Never edit
    // Windows accessibility settings or change animation playback speed.
    if (mode === 'system' || meta.checks.nativeReduced)
      await page.emulateMedia({ reducedMotion: mode === 'system' ? 'reduce' : 'no-preference' })
    await wait(380)
    meta.checks[mode] = await record(page, mode, ready)
    console.log('WebView2', mode, meta.checks[mode].frames, 'captured frames')
  }
}
