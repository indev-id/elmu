import { expect, test } from '@playwright/test'
import { ADMIN_STATE } from './helpers'

// The system's own name, logo and colour, and the moving previews beside the sign-in pages.
const OUT = { cookies: [], origins: [] }

test('a name, logo and colour show everywhere, with Elmu’s copyright kept, until they are reset', async ({ browser }) => {
  const admin = await (await browser.newContext({ storageState: ADMIN_STATE })).newPage()
  const visitor = await (await browser.newContext({ storageState: OUT })).newPage()
  const violations: string[] = []
  visitor.on('console', (m) => { if (/content security policy/i.test(m.text())) violations.push(m.text()) })

  await admin.goto('/settings')
  await admin.getByRole('link', { name: /^Branding/ }).click()
  await expect(admin.getByRole('heading', { name: 'Branding' })).toBeVisible()
  await admin.getByLabel('System name').fill('Trailhead <Answers>')
  await admin.getByRole('button', { name: 'Teal' }).click()
  // A wide picture is taken to spell the name; the switch says so and can be turned off.
  const wide = await admin.evaluate(() => { const c = document.createElement('canvas'); c.width = 600; c.height = 120; const x = c.getContext('2d')!; x.fillStyle = '#0f766e'; x.fillRect(0, 0, 600, 120); return c.toDataURL('image/png').split(',')[1]! })
  await admin.locator('input[type=file]').setInputFiles({ name: 'logo.png', mimeType: 'image/png', buffer: Buffer.from(wide, 'base64') })
  const spells = admin.getByRole('switch')
  await expect(spells).toBeChecked()
  await admin.getByText('The logo already includes the name').click()
  await expect(spells).not.toBeChecked()
  await expect(admin.getByText('Not saved yet')).toBeVisible()
  await admin.getByRole('button', { name: 'Save' }).click()
  await expect(admin.getByText('Saved. This is what everyone sees now.')).toBeVisible()
  await expect(admin).toHaveTitle('Trailhead <Answers>')
  await expect(admin.getByRole('navigation', { name: 'Main' }).getByRole('img', { name: 'Trailhead <Answers>' })).toBeVisible()
  await expect(admin.getByRole('navigation', { name: 'Main' }).getByText(/© \d{4} Elmu/)).toBeVisible()

  await visitor.goto('/')
  await expect(visitor).toHaveTitle('Trailhead <Answers>')
  const logo = visitor.locator('main .brand img')
  await expect(logo).toBeVisible()
  expect(await logo.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(480)
  await expect(visitor.locator('main .brand')).toContainText('Trailhead <Answers>')
  await expect(visitor.getByText(/© \d{4} Elmu/)).toBeVisible()
  await expect(visitor.getByRole('link', { name: 'Elmu', exact: true })).toHaveAttribute('href', 'https://github.com/indev-id/elmu')
  expect(await visitor.getByRole('button', { name: 'Sign in' }).evaluate((b) => getComputedStyle(b).backgroundColor)).toBe('rgb(15, 118, 110)')
  expect(violations).toEqual([])

  await admin.getByRole('button', { name: 'Reset…' }).click()
  await admin.getByRole('button', { name: 'Go back to Elmu’s look' }).click()
  await expect(admin.getByText('Back to Elmu’s own name, logo and colour.')).toBeVisible()
  await visitor.reload()
  await expect(visitor).toHaveTitle('Elmu')
  await expect(visitor.locator('main').getByRole('img', { name: 'Elmu', exact: true })).toBeVisible()
  await admin.context().close(); await visitor.context().close()
})

test('only an admin changes the brand, and only to values that are safe to show', async ({ browser }) => {
  const put = (body: object) => fetch('/api/brand', { method: 'PUT', headers: { 'x-elmu': '1', 'content-type': 'application/json' }, body: JSON.stringify(body) }).then((r) => r.status)
  const visitor = await (await browser.newContext({ storageState: OUT })).newPage()
  await visitor.goto('/')
  expect(await visitor.evaluate(put, { name: 'Mine' })).toBe(401)
  expect((await visitor.request.get('/brand/logo')).status()).toBe(404)
  const admin = await (await browser.newContext({ storageState: ADMIN_STATE })).newPage()
  await admin.goto('/')
  expect(await admin.evaluate(put, { color: 'red;}' })).toBe(400)
  expect(await admin.evaluate(put, { logo: 'data:image/svg+xml;base64,PHN2Zz4=' })).toBe(400)
  expect(await admin.evaluate(put, { name: 'n'.repeat(41) })).toBe(400)
  await admin.context().close(); await visitor.context().close()
})

test('the previews move on, pause, and match the page they are on', async ({ browser }) => {
  const page = await (await browser.newContext({ storageState: OUT })).newPage()
  await page.goto('/')
  await expect(page.getByText('Ask your data in plain words.')).toBeVisible()
  await expect(page.getByText('sold the most, with 412 orders.')).toBeVisible()
  await expect(page.getByText('It only ever reads.')).toBeVisible({ timeout: 15_000 })
  await page.getByRole('button', { name: 'Pause the preview' }).click()
  await page.getByRole('button', { name: '3 of 3: Private columns stay private.' }).click()
  await expect(page.getByText('masked').first()).toBeVisible()
  await page.getByText('Forgot password?').click()
  await expect(page.getByText('An admin makes you a link.')).toBeVisible()
  await page.getByRole('button', { name: /^2 of 3/ }).click()
  await expect(page.getByText('Pick a strong one.')).toBeVisible()
  await page.context().close()
})

test('with less motion asked for, the preview stands still and complete', async ({ browser }) => {
  const page = await (await browser.newContext({ storageState: OUT, reducedMotion: 'reduce' })).newPage()
  await page.goto('/')
  await expect(page.getByText('sold the most, with 412 orders.')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Play the preview' })).toBeVisible()
  await page.context().close()
})
