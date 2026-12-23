import { expect, test } from '@playwright/test'
import { ADMIN_STATE, ask } from './helpers'

test.use({ storageState: ADMIN_STATE })

test('a question is answered from the database, with a lookup and a suggestion', async ({ page }) => {
  await page.goto('/')
  await ask(page, 'How many stores do we have?')
  await expect(page.getByText('4 stores')).toBeVisible()
  // The lookup shows as a step people can open; its query text never reaches the page.
  await expect(page.getByText('List the stores')).toBeVisible()
  await expect(page.locator('body')).not.toContainText('select name, city')
  await expect(page.getByRole('button', { name: 'Which store sold the most last year?' })).toBeVisible()
  await expect(page).toHaveURL(/\/chat\//)
  // The chat is listed with its question as the title.
  await expect(page.getByRole('navigation').getByText('How many stores do we have?')).toBeVisible()
})

test('a numbered list in the message box does not send on Enter', async ({ page }) => {
  await page.goto('/')
  const box = page.getByRole('textbox', { name: 'Ask a question' })
  await box.click()
  await page.keyboard.type('1. ')
  await page.keyboard.type('first point')
  await page.keyboard.press('Enter')
  await page.keyboard.type('second point')
  await expect(box.locator('ol li')).toHaveCount(2)
  await page.keyboard.press('Tab')
  await expect(box.locator('ol ol li, ol li ol li')).toHaveCount(1)
  await expect(page).toHaveURL(/\/$/)
})

test('an answer can be stopped, and keeps going after a reload', async ({ page }) => {
  await page.goto('/')
  await ask(page, 'Tell me about the stores slowly')
  await expect(page.getByText('Word 2.')).toBeVisible()
  // Reloading does not lose the answer: it runs on the server and the page catches up.
  await page.reload()
  await expect(page.getByText('Word 6.')).toBeVisible()
  await page.getByRole('button', { name: 'Stop this answer' }).click()
  await expect(page.getByText('You stopped this answer')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Answer it again' })).toBeVisible()
})

test('another open window hears about a new chat at once', async ({ page, context }) => {
  const other = await context.newPage()
  await other.goto('/')
  await expect(other.getByRole('textbox', { name: 'Ask a question' })).toBeVisible()
  await page.goto('/')
  await ask(page, 'Where are our stores?')
  // No reload: the other window's side menu updates from the server's news, well before any polling would.
  await expect(other.getByRole('navigation').getByText('Where are our stores?')).toBeVisible({ timeout: 4000 })
  await other.close()
})

test('a question that did not get through stays, and can be sent again', async ({ page }) => {
  await page.goto('/')
  await page.route('**/api/chats/ask', (r) => r.fulfill({ status: 503, contentType: 'application/json', body: '{"error":"Elmu is restarting. Ask again in a minute."}' }))
  await ask(page, 'How many stores do we have?')
  await expect(page.getByText('Elmu is restarting. Ask again in a minute.')).toBeVisible()
  await expect(page.locator('main').getByText('How many stores do we have?')).toBeVisible()
  await page.unroute('**/api/chats/ask')
  await page.getByRole('button', { name: 'Try again' }).click()
  await expect(page.getByText('4 stores')).toBeVisible()
  await expect(page.locator('main').getByText('How many stores do we have?')).toHaveCount(1)
  await expect(page).toHaveURL(/\/chat\//)
  // The same in a chat that has answers already.
  await page.route('**/api/chats/ask', (r) => r.fulfill({ status: 429, contentType: 'application/json', body: '{"error":"Too many questions at once."}' }))
  await ask(page, 'And how many stores do we have now?')
  await expect(page.getByText('Too many questions at once.')).toBeVisible()
  await page.unroute('**/api/chats/ask')
  await page.getByRole('button', { name: 'Try again' }).click()
  await expect(page.getByText('Too many questions at once.')).toHaveCount(0)
  await expect(page.getByText('4 stores')).toHaveCount(2)
})

test('words typed while a new chat gets its first answer are kept', async ({ page }) => {
  await page.goto('/')
  // Holds the question back, so there is time to type before the chat has an address of its own.
  let let_go = () => {}
  const held = new Promise<void>((r) => { let_go = r })
  await page.route('**/api/chats/ask', async (r) => { await held; await r.continue() })
  await ask(page, 'How many stores do we have?')
  const box = page.getByRole('textbox', { name: 'Ask a question' })
  await box.click()
  await page.keyboard.type('And which one is')
  let_go()
  await expect(page).toHaveURL(/\/chat\//)
  await expect(page.getByText('4 stores')).toBeVisible()
  await expect(box).toHaveText('And which one is')
})

test('an answer that finishes just as its chat is opened is shown, not reported as a problem', async ({ page }) => {
  await page.goto('/')
  await ask(page, 'How many stores do we have?')
  await expect(page.getByText('4 stores')).toBeVisible()
  await expect(page).toHaveURL(/\/chat\//)
  await expect(page.getByRole('button', { name: 'Send' })).toBeVisible()
  // The page is told the answer is still being written, as it was a moment ago.
  let told = 0
  await page.route(/\/api\/chats\/[0-9a-f-]{36}$/, async (r) => {
    const res = await r.fetch()
    if (told++) return r.fulfill({ response: res })
    const c = await res.json()
    await r.fulfill({ response: res, json: { ...c, running: true, messages: c.messages.slice(0, -1) } })
  })
  await page.reload()
  await expect(page.getByText('4 stores')).toHaveCount(1)
  await expect(page.getByText('Something went wrong')).toHaveCount(0)
  expect(told).toBe(2)
})
