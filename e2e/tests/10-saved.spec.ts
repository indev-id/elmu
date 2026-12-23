import { expect, test, type Page } from '@playwright/test'
import { ADMIN, ADMIN_STATE, ask } from './helpers'

// "This looks wrong", saved questions, email and scheduled answers. The tests build on each other, in order.
test.use({ storageState: ADMIN_STATE })
test.describe.configure({ mode: 'serial' })

const send = (page: Page, path: string, method: string, body?: object) => page.evaluate(async ([path, method, body]) => {
  const r = await fetch(`/api${path}`, { method: method as string, headers: { 'x-elmu': '1', 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined })
  return { status: r.status, body: await r.json() }
}, [path, method, body] as const)
const stores = (page: Page) => page.getByText('Trailhead has 4 stores')

test('an answer is reported, corrected by an admin, and the correction guides later answers', async ({ page }) => {
  await page.goto('/')
  await ask(page, 'How many stores do we have?')
  await expect(stores(page)).toBeVisible()
  await page.getByRole('button', { name: 'This looks wrong' }).click()
  await page.getByLabel(/^What looks wrong/).fill('The online shop is not a store.')
  await page.getByRole('button', { name: 'Send to an admin' }).click()
  await expect(page.getByText('You reported this answer')).toBeVisible()
  const chat = page.url()
  // Still there after opening the chat again.
  await page.reload()
  await expect(page.getByText('You reported this answer')).toBeVisible()

  await page.getByRole('link', { name: 'Reported answers' }).click()
  await expect(page.getByRole('link', { name: 'Reported answers' })).toContainText('1')
  await page.locator('main').getByRole('link', { name: /How many stores do we have/ }).click()
  await expect(page.getByText('The online shop is not a store.')).toBeVisible()
  await expect(stores(page)).toBeVisible()
  await page.getByText('List the stores').last().click()
  await expect(page.getByText('select name, city from shop.stores order by id')).toBeVisible()
  await page.getByRole('button', { name: /^It was wrong/ }).click()
  await page.getByLabel(/^What should Elmu do/).fill('Do not count the online shop as a store.')
  await page.getByLabel(/^Reply to/).fill('You are right, thanks.')
  await page.getByRole('button', { name: 'Save correction' }).click()
  await expect(page.getByText('What was decided')).toBeVisible()

  await page.goto(chat)
  await expect(page.getByText('An admin corrected this')).toBeVisible()
  await expect(page.getByText('You are right, thanks.')).toBeVisible()
  await ask(page, 'What are your corrections?')
  await expect(page.getByText('Corrections I follow: Do not count the online shop as a store.')).toBeVisible()

  // Turned off, it is no longer told.
  await page.goto('/reports/corrections')
  await page.getByRole('switch', { name: /Do not count the online shop/ }).click({ force: true })
  await expect(page.getByRole('switch', { name: /Do not count the online shop/ })).not.toBeChecked()
  await page.goto('/')
  await ask(page, 'What are your corrections?')
  await expect(page.getByText('Corrections I follow: none.')).toBeVisible()
})

test('a report cannot be made about someone else’s answer', async ({ page }) => {
  await page.goto('/')
  const r = await send(page, '/reports', 'POST', { message: 999999, note: '' })
  expect(r.status).toBe(404)
})

test('an admin sets up email and gets a test', async ({ page }) => {
  await page.goto('/settings')
  await expect(page.getByRole('link', { name: /^Email/ })).toContainText('Not set up')
  await page.getByRole('link', { name: /^Email/ }).click()
  await page.getByRole('button', { name: /^Another service/ }).click()
  await page.getByLabel('Mail server').fill('mail')
  await page.getByLabel('Encryption').selectOption('none')
  await page.getByLabel('Port', { exact: true }).fill('1025')
  await page.getByLabel('Send from').fill('elmu@trailhead.example')
  await page.getByRole('button', { name: 'Send me a test' }).click()
  await expect(page.getByText(`Sent a test to ${ADMIN.email}`)).toBeVisible()
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByText('Saved. People can now')).toBeVisible()

  // A password never goes over an open connection, and is never shown again.
  const open = await send(page, '/mail', 'PUT', { host: 'mail', port: 1025, security: 'none', user: 'me', password: 'secret', from: 'elmu@trailhead.example' })
  expect(open.status).toBe(400)
  const wrong = await send(page, '/mail/test', 'POST', { host: 'mail', port: 1, security: 'none', from: 'elmu@trailhead.example' })
  expect(wrong.body.error).toContain('could not talk to the mail server at mail:1')
})

test('a question is saved from an answer, asked again, and put on a schedule', async ({ page }) => {
  await page.goto('/')
  await ask(page, 'Which stores are there today?')
  await expect(stores(page)).toBeVisible()
  await page.getByRole('button', { name: 'Save question' }).click()
  await expect(page.getByRole('textbox', { name: 'Question', exact: true })).toHaveValue('Which stores are there today?')
  await page.getByLabel('Short name').fill('Store list')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await page.getByRole('link', { name: 'Open saved questions' }).click()
  await expect(page.getByRole('heading', { name: 'Store list' })).toBeVisible()

  await page.getByRole('button', { name: 'Ask now' }).click()
  await expect(page).toHaveURL(/\/chat\//)
  await expect(page.getByText('Asked again, looked up as before.')).toBeVisible()
  await expect(page.getByLabel('Chat title')).toHaveValue('Store list')
  // The note to the AI is not part of what the person sees.
  await expect(page.getByText('This is a saved question')).toHaveCount(0)

  await page.goto('/saved')
  await page.getByRole('button', { name: 'Schedule', exact: true }).click()
  await page.getByLabel('How often').selectOption('day')
  const soon = await page.evaluate(() => { const d = new Date(Date.now() + 60_000); return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}` })
  await page.getByLabel('Time', { exact: true }).fill(soon)
  await page.getByRole('switch', { name: /by email/ }).click({ force: true })
  await page.getByRole('button', { name: 'Save schedule' }).click()
  await expect(page.getByText(`Every day at ${soon}, also by email`)).toBeVisible()

  const bad = await send(page, `/saved/${(await send(page, '/saved', 'GET')).body.saved[0].id}/schedule`, 'PUT', { every: 'day', at: '09:00', zone: 'Mars/Base' })
  expect(bad.status).toBe(400)
})

test('the scheduled answer comes by itself, in the chat and by email', async ({ page, request }) => {
  test.setTimeout(200_000)
  await page.goto('/')
  await expect.poll(async () => {
    const r = await (await request.get('http://mail:8025/api/v1/messages')).json()
    return r.messages.filter((m: { Subject: string }) => m.Subject === 'Store list').length
  }, { timeout: 180_000, intervals: [3000] }).toBe(1)
  const list = await (await request.get('http://mail:8025/api/v1/messages')).json()
  const { ID, To } = list.messages.find((m: { Subject: string }) => m.Subject === 'Store list')
  expect(To[0].Address).toBe(ADMIN.email)
  const mail = await (await request.get(`http://mail:8025/api/v1/message/${ID}`)).json()
  expect(mail.HTML).toContain('<strong>4 stores</strong>')
  expect(mail.Text).toContain('/chat/')
  expect(mail.HTML).not.toContain('select name')
  await page.goto('/saved')
  await expect(page.getByText(/^Next /)).toBeVisible()
  await page.getByRole('link', { name: /^Last asked/ }).click()
  await expect(page.getByText('Asked again, looked up as before.')).toHaveCount(2)
})
