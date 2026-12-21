import { expect, test } from '@playwright/test'
import { ADMIN, ADMIN_STATE, looks } from './helpers'

test('setup makes the admin, the workspace, the AI and the first source', async ({ page }) => {
  await page.goto('/setup#e2e-setup-code-0123456789')
  await page.getByLabel('Your name').waitFor()
  await looks(page, 'setup-name')

  await page.getByLabel('Your name').fill(ADMIN.name)
  await page.keyboard.press('Enter')
  await expect(page.getByText('Nice to meet you, Alex')).toBeVisible()
  await page.getByLabel('Work email').fill(ADMIN.email)
  await page.keyboard.press('Enter')
  await page.getByLabel('Password', { exact: true }).fill(ADMIN.password)
  await page.getByRole('button', { name: 'Create my account' }).click()

  await page.getByLabel('Workspace name').fill('Trailhead')
  await page.keyboard.press('Enter')
  await expect(page.getByText('What does Trailhead do?')).toBeVisible()
  await page.getByRole('button', { name: 'Skip', exact: true }).click()

  // The stand-in AI speaks the OpenAI API, so it is added as "Other".
  await page.getByRole('button', { name: /^Other/ }).waitFor()
  await looks(page, 'setup-ai')
  await page.getByRole('button', { name: /^Other/ }).click()
  await page.getByLabel('Server address').fill('http://ai:9000/v1')
  await page.getByRole('button', { name: 'Find models' }).click()
  await page.getByRole('button', { name: 'Test and continue' }).click()

  await expect(page.getByText('What should Elmu read first?')).toBeVisible()
  await looks(page, 'setup-source')
  await page.getByRole('button', { name: /PostgreSQL/ }).first().click()
  await page.getByLabel('Name people will see').fill('Shop')
  await page.getByLabel('Host').fill('shop')
  await page.getByLabel('Database').fill('shop')
  await page.getByLabel('User').fill('elmu_reader')
  await page.getByLabel('Password', { exact: true }).fill('try-elmu-demo')
  await page.getByRole('button', { name: 'Check connection' }).click()
  await page.getByRole('button', { name: 'Save source' }).click()

  await page.getByRole('button', { name: 'Ask your first question' }).click()
  await expect(page.getByRole('textbox', { name: 'Ask a question' })).toBeVisible()
  // The account menu says where Elmu's source code is, as its licence asks.
  await page.getByRole('button', { name: 'Account and settings' }).click()
  await expect(page.getByRole('link', { name: /Source code/ })).toHaveAttribute('href', 'https://github.com/indev-id/elmu')
  await page.keyboard.press('Escape')
  await page.context().storageState({ path: ADMIN_STATE })
})
