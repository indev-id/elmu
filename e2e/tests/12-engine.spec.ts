import { expect, test } from '@playwright/test'
import { ADMIN_STATE } from './helpers'

test.use({ storageState: ADMIN_STATE })

test('a provider is added, edited and removed in popups', async ({ page }) => {
  await page.goto('/engine')
  const rows = page.getByRole('listitem').filter({ has: page.getByRole('button', { name: 'Edit standin-1' }) })
  await expect(rows).toHaveCount(1)
  // The page itself holds no form until one is asked for.
  await expect(page.getByLabel('Anthropic API key')).toHaveCount(0)

  await page.getByRole('button', { name: 'Add provider' }).click()
  const add = page.getByRole('dialog', { name: 'Add a provider' })
  await expect(add.getByLabel('Anthropic API key')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(add).toHaveCount(0)

  await page.getByRole('button', { name: 'Add provider' }).click()
  await add.getByRole('button', { name: /^Other/ }).click()
  await add.getByLabel('Server address').fill('http://ai:9000/second')
  // A stray click beside the popup does not lose what was typed.
  await page.mouse.click(5, 5)
  await expect(add).toBeVisible()
  await add.getByRole('button', { name: 'Find models' }).click()
  await expect(add.getByLabel('Model')).toHaveValue('standin-1')
  await add.getByRole('button', { name: 'Test and save' }).click()
  await expect(add).toHaveCount(0)
  await expect(rows).toHaveCount(2)

  // The primary one cannot be removed while there is another.
  const edit = page.getByRole('dialog', { name: 'Edit standin-1' })
  await rows.filter({ hasNot: page.getByRole('button', { name: 'Set as primary' }) }).getByRole('button', { name: 'Edit standin-1' }).click()
  await expect(edit.getByText('make another primary first')).toBeVisible()
  await expect(edit.getByRole('button', { name: 'Remove' })).toHaveCount(0)
  await edit.getByRole('button', { name: 'Close' }).click()
  await expect(edit).toHaveCount(0)

  const second = rows.filter({ has: page.getByRole('button', { name: 'Set as primary' }) })
  await second.getByRole('button', { name: 'Edit standin-1' }).click()
  await expect(edit.getByRole('button', { name: 'Test and save' })).toBeDisabled()
  await edit.getByLabel('API key, if it needs one').fill('a-made-up-key')
  await edit.getByRole('button', { name: 'Test and save' }).click()
  await expect(edit).toHaveCount(0)

  await second.getByRole('button', { name: 'Edit standin-1' }).click()
  await expect(edit.getByLabel('Replace the API key')).toBeVisible()
  await edit.getByRole('button', { name: 'Remove' }).click()
  await edit.getByRole('button', { name: 'Remove it and its key' }).click()
  await expect(edit).toHaveCount(0)
  await expect(rows).toHaveCount(1)
})
