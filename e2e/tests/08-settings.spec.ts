import { expect, test, type Page } from '@playwright/test'
import { ADMIN_STATE } from './helpers'

// The Settings page: what an admin sets for the whole workspace.
test.use({ storageState: ADMIN_STATE })

const put = (page: Page, body: object) => page.evaluate(async (body) => {
  const r = await fetch('/api/limits', { method: 'PUT', headers: { 'x-elmu': '1', 'content-type': 'application/json' }, body: JSON.stringify(body) })
  return { status: r.status, body: await r.json() }
}, body)

test('the sidebar leads to the Settings overview, and from there the workspace is renamed', async ({ page, browser }) => {
  await page.goto('/')
  await page.getByRole('link', { name: 'Settings', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible()
  // Each part has its own page; the overview shows where each stands.
  await expect(page.getByRole('link', { name: /^Sign-in/ })).toContainText('Passwords only')
  await page.getByRole('link', { name: /^Workspace/ }).click()
  await expect(page.getByRole('heading', { name: 'Workspace', exact: true })).toBeVisible()
  const name = page.getByLabel('Workspace name')
  await expect(name).toHaveValue('Trailhead')
  await name.fill('Trailhead Outfitters')
  await page.getByLabel('What the workspace does').fill('We sell outdoor gear online.')
  await page.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByText('Saved.')).toBeVisible()

  const p = await (await browser.newContext({ storageState: { cookies: [], origins: [] } })).newPage()
  await p.goto('/')
  await expect(p.getByText('Sign in to Trailhead Outfitters.')).toBeVisible()
  await p.context().close()

  await name.fill('Trailhead')
  await page.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByText('Saved.')).toBeVisible()
})

test('limits are saved, checked, and set back to the defaults', async ({ page }) => {
  await page.goto('/settings/storage')
  const part = page.locator('main')
  const days = part.getByLabel('Keep activity history')
  await expect(days).toHaveValue('180')
  await expect(part.getByText('Default 2 GB.')).toBeVisible()
  await days.fill('90')
  await part.getByLabel('Time for a question on files').fill('300')
  await part.getByRole('button', { name: 'Save' }).click()
  await expect(part.getByText('Saved. The new limits apply now.')).toBeVisible()
  await page.reload()
  await expect(days).toHaveValue('90')
  await expect(part.getByLabel('Time for a question on files')).toHaveValue('300')

  // The server checks too, and names what is wrong.
  const r = await put(page, { activity_days: 90, usage_days: 400, files_max_gb: 20, files_query_seconds: 5, files_memory_gb: 2 })
  expect(r.status).toBe(400)
  expect(r.body.error).toContain('Time for a question on files must be from 10 to 3600.')

  await part.getByRole('button', { name: 'Use the defaults' }).click()
  await expect(part.getByText('Back to the defaults.')).toBeVisible()
  await expect(days).toHaveValue('180')
  await expect(part.getByRole('button', { name: 'Use the defaults' })).toHaveCount(0)
})

test('the server page says where its values come from, and the rest of Elmu is a click away', async ({ page }) => {
  await page.goto('/settings/server')
  const server = page.locator('main')
  await expect(server.getByText('http://elmu:3568')).toBeVisible()
  await expect(server.getByText('ELMU_PUBLIC_URL')).toBeVisible()
  await page.getByRole('link', { name: 'Settings', exact: true }).last().click()
  await page.getByRole('link', { name: /^AI engine Models/ }).click()
  await expect(page.getByRole('heading', { name: 'AI engine' })).toBeVisible()
})
