import { expect, test } from '@playwright/test'
import { ADMIN_STATE, ask } from './helpers'

test.use({ storageState: ADMIN_STATE })

test('rules for the AI are told to it, except the ones switched off', async ({ page }) => {
  await page.goto('/engine')
  await page.getByRole('button', { name: 'Never give legal, medical or investment advice.' }).click()
  await page.getByRole('button', { name: 'Add a rule' }).click()
  await page.getByRole('button', { name: /How to answer/ }).click()
  await page.getByRole('textbox', { name: 'Rule 2' }).fill('Answer like a friendly guide.')
  await page.getByRole('button', { name: 'Add a rule' }).click()
  await page.getByRole('button', { name: /How to answer/ }).click()
  await page.getByRole('textbox', { name: 'Rule 3' }).fill('Answer in French.')
  await page.getByRole('switch', { name: 'Rule 3 on' }).uncheck({ force: true })
  await page.getByRole('button', { name: 'Save rules' }).click()
  await expect(page.getByText('Saved. New answers follow them.')).toBeVisible()
  await page.reload()
  await expect(page.getByText('2 of 3 on')).toBeVisible()
  await expect(page.getByRole('combobox', { name: 'Kind of rule 1' })).toHaveValue('never')
  // Changes can be dropped without saving.
  await page.getByRole('textbox', { name: 'Rule 2' }).fill('Answer like a pirate.')
  await expect(page.getByText('Unsaved changes')).toBeVisible()
  await page.getByRole('button', { name: 'Discard changes' }).click()
  await expect(page.getByRole('textbox', { name: 'Rule 2' })).toHaveValue('Answer like a friendly guide.')
  await expect(page.getByText('Unsaved changes')).toHaveCount(0)

  await page.goto('/')
  await ask(page, 'What are your rules?')
  const answer = page.getByText(/Rules I follow/)
  await expect(answer).toContainText('Never give legal, medical or investment advice.')
  await expect(answer).toContainText('Answer like a friendly guide.')
  await expect(answer).not.toContainText('French')
})

test('with web search on, the AI searches and the answer shows where it looked', async ({ page }) => {
  await page.goto('/engine')
  await page.getByRole('switch', { name: 'Web search' }).check({ force: true })
  // Only Anthropic models search by themselves; the stand-in AI is not one.
  await expect(page.getByRole('button', { name: /Your AI provider/ })).toBeDisabled()
  await page.getByRole('button', { name: /SearXNG/ }).click()
  await page.getByLabel('Server address').fill('http://ai:9000')
  await page.getByRole('button', { name: 'Test and save' }).click()
  await expect(page.getByText('Saved. The AI can search the web from the next question.')).toBeVisible()

  await page.goto('/')
  await ask(page, 'What do hiking boots cost online?')
  await expect(page.getByText('Good hiking boots cost about')).toBeVisible()
  const step = page.locator('details.step', { hasText: 'Searched the web for' })
  await expect(step).toContainText('hiking boots prices')
  await expect(step).toContainText('2 results')
  await step.locator('summary').click()
  await expect(step.getByRole('link', { name: /Hiking boot prices in 2026/ })).toHaveAttribute('href', 'https://example.com/boots')

  // The switch saves by itself: off, then on again with the settings already saved.
  await page.goto('/engine')
  await page.getByRole('switch', { name: 'Web search' }).uncheck({ force: true })
  await expect(page.getByText('Web search is off.')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Test and save' })).toHaveCount(0)
  await page.reload()
  await expect(page.getByRole('switch', { name: 'Web search' })).not.toBeChecked()
  await page.getByRole('switch', { name: 'Web search' }).check({ force: true })
  await expect(page.getByText('Web search is on from the next question.')).toBeVisible()
  await expect(page.getByLabel('Server address')).toHaveValue('http://ai:9000')
  // Off again, so other tests do not search.
  await page.getByRole('switch', { name: 'Web search' }).uncheck({ force: true })
  await expect(page.getByText('Web search is off.')).toBeVisible()
})
