import { test } from '@playwright/test'
import { ADMIN_STATE, looks } from './helpers'

// Records how each page is drawn, for comparing two builds after a styling change. Only runs with LOOKS set.
test.skip(!process.env.LOOKS, 'Set LOOKS to record how pages look.')

test.describe('signed in', () => {
  test.use({ storageState: ADMIN_STATE })

  test('pages', async ({ page }) => {
    const visit = async (path: string, name: string) => { await page.goto(path); await page.waitForTimeout(1200); await looks(page, name) }
    await visit('/', 'home')
    await page.getByRole('navigation').getByText('How many stores do we have?').first().click()
    await page.getByText('4 stores').first().waitFor()
    await looks(page, 'chat')
    await page.getByText('List the stores').first().click()
    await looks(page, 'chat-step-open')
    await visit('/sources', 'sources')
    await page.getByText('Shop', { exact: true }).first().click()
    await page.waitForTimeout(1200)
    await looks(page, 'source-tables')
    for (const tab of ['Preview', 'Privacy rules', 'Connection']) {
      await page.getByRole('tab', { name: tab }).click()
      await page.waitForTimeout(1200)
      await looks(page, `source-${tab.toLowerCase().replace(' ', '-')}`)
    }
    await visit('/sources/new', 'add-source')
    await page.getByRole('button', { name: /PostgreSQL/ }).first().click()
    await looks(page, 'add-source-form')
    await visit('/people', 'people')
    await page.getByText('Ayu Putri').first().click().catch(() => {})
    await looks(page, 'people-person')
    await visit('/engine', 'engine')
    await visit('/developers', 'developers')
    await visit('/account', 'account')
    await page.goto('/')
    await page.getByRole('button', { name: /Search chats/ }).click()
    await page.getByRole('combobox').or(page.getByRole('searchbox')).first().fill('stores')
    await page.waitForTimeout(800)
    await looks(page, 'search')
  })
})

test('signed out', async ({ browser }) => {
  const context = await browser.newContext({ storageState: { cookies: [], origins: [] } })
  const page = await context.newPage()
  await page.goto('/')
  await page.getByRole('button', { name: 'Sign in' }).waitFor()
  await looks(page, 'sign-in')
  await page.getByText('Forgot password?').click()
  await looks(page, 'forgot')
  await context.close()
})
