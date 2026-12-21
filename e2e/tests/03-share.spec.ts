import { expect, test } from '@playwright/test'
import { ADMIN_STATE, ask } from './helpers'

test.use({ storageState: ADMIN_STATE })

test('a chat shared with a public link opens without signing in', async ({ page, browser }) => {
  await page.goto('/')
  await ask(page, 'Which stores do we have?')
  await expect(page.getByText('4 stores')).toBeVisible()
  await page.getByRole('button', { name: 'Share', exact: true }).click()
  await page.getByRole('button', { name: /^Anyone with the link No sign-in/ }).click()
  await page.getByRole('button', { name: 'Create link' }).click()
  const link = await page.getByRole('textbox', { name: 'Link' }).inputValue()
  expect(link).toContain('/s/')

  const stranger = await browser.newContext({ storageState: { cookies: [], origins: [] } })
  const p = await stranger.newPage()
  await p.goto(link.replace(/^https?:\/\/[^/]+/, ''))
  await expect(p.getByText('4 stores')).toBeVisible()
  await expect(p.getByRole('textbox', { name: 'Ask a question' })).toHaveCount(0)
  await stranger.close()

  // Stopping the share turns the link off at once.
  await page.getByRole('button', { name: 'Stop sharing' }).click()
  const late = await browser.newContext({ storageState: { cookies: [], origins: [] } })
  const q = await late.newPage()
  await q.goto(link.replace(/^https?:\/\/[^/]+/, ''))
  await expect(q.getByText('4 stores')).toHaveCount(0)
  await late.close()
})
