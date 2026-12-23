// Records the pictures in the README from the real app: a throwaway Elmu, the demo shop, and the stand-in AI.
// A picture is taken after every step and given the time it should show, so the GIFs play smoothly even when recorded
// on a slow computer. record.sh runs it and turns the frames into GIFs. The lookups and figures are real; the AI's words are scripted.
import { chromium } from '@playwright/test'
import { mkdirSync, rmSync, writeFileSync } from 'node:fs'

const SIZE = { width: 1040, height: 680 }
const only = process.argv.slice(2)
const browser = await chromium.launch()
const context = await browser.newContext({ baseURL: process.env.ELMU_URL, storageState: '.auth/admin.json', viewport: SIZE })
const page = await context.newPage()
page.setDefaultTimeout(60_000)
const api = (path, method = 'GET', body) => page.evaluate(async ([path, method, body]) => {
  const r = await fetch(`/api${path}`, { method, headers: { 'x-elmu': '1', 'content-type': 'application/json' }, body: body && JSON.stringify(body) })
  return r.json().catch(() => null)
}, [path, method, body])

// The headless browser draws no pointer, so this one follows the mouse. As a popover it also shows above popups.
async function pointer() {
  await page.evaluate(() => {
    if (document.getElementById('pointer')) return
    const p = document.createElement('div')
    p.id = 'pointer'; p.popover = 'manual'
    p.innerHTML = '<svg width="22" height="22" viewBox="0 0 24 24"><path d="M5 2l14 11-6.3.9 3.6 7-2.9 1.4-3.5-7L5 19.500z" fill="#180161" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>'
    Object.assign(p.style, { position: 'fixed', inset: 'auto', left: '0', top: '0', margin: '0', padding: '0', border: '0', background: 'none', overflow: 'visible', pointerEvents: 'none' })
    document.body.append(p); p.showPopover()
    addEventListener('mousemove', (e) => { p.style.transform = `translate(${e.clientX - 4}px, ${e.clientY - 2}px)` }, true)
    new MutationObserver(() => { p.hidePopover(); p.showPopover() }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ['open'] })
  })
  await page.mouse.move(at.x, at.y)
}
const at = { x: 620, y: 420 }

let shots
/** One picture of the page as it is now, shown for `ms`. Taken again if the page scrolled meanwhile, which shifts the picture. */
async function snap(ms) {
  if (!shots) return
  const place = () => page.evaluate(() => scrollY)
  let picture, before, after = await place()
  do { before = after; picture = await page.screenshot({ type: 'jpeg', quality: 100, caret: 'initial' }); after = await place() } while (before !== after)
  shots.push([ms, picture])
}
/** Stays for `ms`: a few pictures while things settle, then a still one. */
async function pause(ms) {
  for (let i = 0; i < 4 && ms > 160; i++, ms -= 80) { await snap(80); await page.waitForTimeout(50) }
  await page.waitForTimeout(150); await snap(ms)
}
/** Films until something is there, such as the end of an answer. Each picture stays as long as it really took. */
async function until(target) {
  for (const end = Date.now() + 60_000; !(await target.isVisible());) {
    if (Date.now() > end) throw new Error(`Never came: ${target}`)
    const began = Date.now(), last = shots.length
    await snap(0); await page.waitForTimeout(40)
    shots[last][0] = Math.min(Date.now() - began, 600)
  }
}
async function glide(x, y) {
  const from = { ...at }, n = Math.max(3, Math.min(10, Math.round(Math.hypot(x - at.x, y - at.y) / 45)))
  for (let i = 1; i <= n; i++) {
    const t = i / n, e = t * t * (3 - 2 * t)
    at.x = from.x + (x - from.x) * e; at.y = from.y + (y - from.y) * e
    await page.mouse.move(at.x, at.y); await snap(45)
  }
}
async function to(target) {
  const inside = (b) => b && b.y > 8 && b.y + b.height < SIZE.height - 8
  if (!inside(await target.boundingBox())) await show(target)
  const b = await target.boundingBox()
  await glide(b.x + Math.min(b.width / 2, 120), b.y + b.height / 2)
}
const click = async (target) => { await to(target); await snap(140); await page.mouse.down(); await page.mouse.up(); await pause(400) }
async function type(text) { for (const two of text.match(/.{1,2}/gs)) { await page.keyboard.type(two); await snap(70) } }
const fill = async (target, text) => { await click(target); await page.keyboard.press('ControlOrMeta+a'); await type(text) }
const button = (name, exact) => page.getByRole('button', { name, exact })
/** Scrolls until something is well inside the page, the way a person would. */
async function show(target) {
  await target.waitFor()
  const b = await target.boundingBox()
  await scroll(b.y + b.height / 2 - SIZE.height * 0.6)
}
async function scroll(by) { for (let i = 0; i < 10; i++) { await page.mouse.wheel(0, by / 10); await page.waitForTimeout(30); await snap(45) } }

/** Films what `act` does, as one GIF. */
async function film(name, act) {
  if (only.length && !only.includes(name)) return
  const dir = `test-results/record/${name}`
  rmSync(dir, { recursive: true, force: true }); mkdirSync(dir, { recursive: true })
  await pointer()
  shots = []
  try { await act() } catch (e) { await page.screenshot({ path: `test-results/${name}-failed.png` }); throw e }
  const file = (i) => `${String(i).padStart(4, '0')}.jpg`
  shots.forEach(([, picture], i) => writeFileSync(`${dir}/${file(i)}`, picture))
  writeFileSync(`${dir}/list.txt`, `${shots.map(([ms], i) => `file ${file(i)}\nduration ${ms / 1000}`).join('\n')}\nfile ${file(shots.length - 1)}\n`)
  console.log(name, shots.length, 'pictures,', (shots.reduce((n, [ms]) => n + ms, 0) / 1000).toFixed(1), 'seconds')
  shots = undefined
}

await page.goto('/')
for (const c of (await api('/chats')).chats ?? []) await api(`/chats/${c.id}`, 'DELETE')

// A login that can write is turned down, then one that can only read is connected.
if (!only.length || only.includes('connect')) {
  for (const s of (await api('/sources')) ?? []) await api(`/sources/${s.id}`, 'DELETE', { confirm: s.name })
  await page.goto('/sources/new'); await page.getByRole('button', { name: /PostgreSQL/ }).first().waitFor(); await pause(500)
  await film('connect', async () => {
    await pause(700)
    await click(page.getByRole('button', { name: /PostgreSQL/ }).first())
    await fill(page.getByLabel('Name people will see'), 'Shop')
    await fill(page.getByLabel('Host'), 'shop')
    await fill(page.getByLabel('Database'), 'shop')
    await fill(page.getByLabel('User'), 'shop_owner')
    await fill(page.getByLabel('Password', { exact: true }), 'e2e-only')
    await click(button('Check connection'))
    await until(page.locator('main').getByRole('alert').first()); await show(page.locator('main').getByRole('alert').first()); await pause(3400)
    await fill(page.getByLabel('User'), 'elmu_reader')
    await fill(page.getByLabel('Password', { exact: true }), 'try-elmu-demo')
    await click(button('Check connection'))
    await until(button('Save source')); await show(button('Save source')); await pause(2400)
    await click(button('Save source'))
    await pause(3500)
  })
}

// A question, its lookups, figures and chart; then one about people, who come back masked.
await page.goto('/'); await page.getByRole('textbox', { name: 'Ask a question' }).waitFor(); await pause(500)
await film('ask', async () => {
  await pause(500)
  await click(page.getByRole('textbox', { name: 'Ask a question' }))
  await type('How is revenue this year compared with last year?')
  await pause(300); await page.keyboard.press('Enter')
  await until(button('Who are our best customers this year?')); await pause(700)
  await scroll(-330); await pause(2400); await scroll(400); await pause(900)
  await click(button('Who are our best customers this year?'))
  await until(button('How often do they order?')); await pause(3600)
})

// An answer is reported, and an admin's correction guides the next ones.
await film('correct', async () => {
  await click(button('This looks wrong').first())
  await type('Shipping counts as revenue here.'); await pause(500)
  await click(button('Send to an admin'))
  await until(page.getByText('You reported this answer')); await pause(1200)
  await click(page.getByRole('link', { name: 'Reported answers' }))
  await pointer(); await pause(600)
  await click(page.locator('main').getByRole('link', { name: /How is revenue/ }))
  await until(button(/^It was wrong/)); await pointer(); await pause(700)
  await click(button(/^It was wrong/)); await pause(300)
  await fill(page.getByLabel(/^What should Elmu do/), 'Revenue includes shipping.')
  await fill(page.getByLabel(/^Reply to/), 'Good catch, fixed.'); await pause(300)
  await click(button('Save correction'))
  await until(page.getByText('What was decided')); await show(page.getByText('What was decided')); await pause(2800)
})

// The same question, saved and put on a schedule.
await page.goto('/'); await page.getByRole('navigation').getByRole('link', { name: /How is revenue/ }).click()
await button('Save question').first().waitFor(); await pause(800)
await film('schedule', async () => {
  await click(button('Save question').first())
  await fill(page.getByLabel('Short name'), 'Weekly revenue'); await pause(300)
  await click(button('Save', true))
  await until(page.getByRole('link', { name: 'Open saved questions' })); await pause(700)
  await click(page.getByRole('link', { name: 'Open saved questions' }))
  await pointer(); await pause(900)
  await click(button('Schedule', true)); await pause(500)
  await page.getByLabel('How often').selectOption('week'); await pause(700)
  await click(button('Save schedule')); await pause(2600)
})

await browser.close()
