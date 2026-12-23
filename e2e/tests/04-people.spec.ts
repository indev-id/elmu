import { expect, test } from '@playwright/test'
import { ADMIN_STATE, ask } from './helpers'

test.use({ storageState: ADMIN_STATE })

test('an invited member joins with the link and only sees what a member may', async ({ page, browser }) => {
  await page.goto('/people')
  await page.getByRole('button', { name: 'Invite people' }).click()
  await page.getByLabel('Email addresses').fill('ayu.putri@trailhead.example')
  await expect(page.getByText('Ayu Putri')).toBeVisible()
  // New people get no sources until an admin picks some.
  await page.getByRole('switch', { name: 'Can ask about Shop' }).check({ force: true })
  // Elmu cannot send email, so the admin copies the link; the test reads it from the answer instead of the clipboard.
  const made = page.waitForResponse((r) => r.url().endsWith('/api/invites') && r.request().method() === 'POST')
  await page.getByRole('button', { name: 'Make invite link' }).click()
  const link: string = (await (await made).json()).links[0].link
  await expect(page.getByRole('button', { name: 'Copy link' })).toBeVisible()
  expect(link).toContain('/invite')
  await page.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByText('Invited').first()).toBeVisible()

  const ayu = await browser.newContext({ storageState: { cookies: [], origins: [] } })
  const p = await ayu.newPage()
  await p.goto(link.replace(/^https?:\/\/[^/]+/, ''))
  await expect(p.getByLabel('Your name')).toHaveValue('Ayu Putri')
  await p.getByLabel('Password', { exact: true }).fill('a-member-password-123')
  await p.getByRole('button', { name: 'Join' }).click()
  await expect(p.getByRole('textbox', { name: 'Ask a question' })).toBeVisible()
  // Members do not manage people, and cannot read the list through the API either.
  await p.goto('/people')
  await expect(p.getByRole('button', { name: 'Invite people' })).toHaveCount(0)
  const status = await p.evaluate(() => fetch('/api/people', { headers: { 'x-elmu': '1' } }).then((r) => r.status))
  expect(status).toBe(403)
  await ayu.close()

  await page.reload()
  await expect(page.getByText('Ayu Putri')).toBeVisible()
  await expect(page.getByText('Active').first()).toBeVisible()
})

test('an account made with a password can sign in and ask', async ({ page, browser }) => {
  await page.goto('/people')
  await page.getByRole('button', { name: 'Invite people' }).click()
  await page.getByRole('button', { name: /^Set a password/ }).click()
  await page.getByLabel('Email address').fill('bima@trailhead.example')
  await page.getByRole('dialog').getByLabel('Password', { exact: true }).fill('a-password-for-bima-1')
  await page.getByRole('switch', { name: 'Can ask about Shop' }).check({ force: true })
  await page.getByRole('button', { name: 'Create account' }).click()
  await expect(page.getByText('Account ready')).toBeVisible()
  await page.getByRole('button', { name: 'Done' }).click()

  const bima = await browser.newContext({ storageState: { cookies: [], origins: [] } })
  const p = await bima.newPage()
  await p.goto('/')
  await p.getByLabel('Email', { exact: true }).fill('bima@trailhead.example')
  await p.getByLabel('Password', { exact: true }).fill('a-password-for-bima-1')
  await p.getByRole('button', { name: 'Sign in' }).click()
  // An admin chose this password, so Bima is asked to choose one only they know.
  await expect(p.getByText('Choose your own password')).toBeVisible()
  await p.getByLabel('The password you were given').fill('a-password-for-bima-1')
  await p.getByLabel('New password').fill('bimas-own-password-22')
  await p.getByRole('button', { name: 'Save and continue' }).click()
  await expect(p.getByRole('textbox', { name: 'Ask a question' })).toBeVisible()
  await ask(p, 'How many stores do we have?')
  await expect(p.getByText('4 stores')).toBeVisible()

  // Bima connects an AI app, which asks with his access.
  const app = await (await p.request.post('/oauth/register', { data: { client_name: 'Notes app', redirect_uris: ['http://localhost:9999/back'] } })).json()
  const q = new URLSearchParams({ client_id: app.client_id, redirect_uri: 'http://localhost:9999/back', response_type: 'code', code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM', code_challenge_method: 'S256', state: 'x' })
  await p.goto(`/oauth/authorize?${q}`)
  await p.route('http://localhost:9999/**', (r) => r.fulfill({ body: 'back' }))
  await p.getByRole('button', { name: 'Allow access' }).click()
  await expect(p).toHaveURL(/localhost:9999\/back\?.*code=/)
  // The app trades the code for its key, which is when it counts as connected.
  const traded = await p.request.post('/oauth/token', { form: { grant_type: 'authorization_code', client_id: app.client_id, redirect_uri: 'http://localhost:9999/back',
    code: new URL(p.url()).searchParams.get('code')!, code_verifier: 'dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk' } })
  expect(traded.status()).toBe(200)

  // The admin disconnects it, then signs Bima out everywhere.
  await page.reload()
  await page.getByRole('row', { name: /Bima/ }).click()
  const panel = page.getByRole('dialog')
  await expect(panel.getByRole('list', { name: 'Connected apps' }).getByText('Notes app')).toBeVisible()
  await panel.getByRole('button', { name: 'Disconnect…' }).click()
  await panel.getByRole('button', { name: 'Disconnect Notes app' }).click()
  await expect(panel.getByText('Bima has not connected any AI apps.')).toBeVisible()
  await p.goto('/')
  await expect(p.getByRole('textbox', { name: 'Ask a question' })).toBeVisible()
  await panel.getByRole('button', { name: 'Sign out everywhere…' }).click()
  await panel.getByRole('button', { name: 'Sign Bima out everywhere' }).click()
  await expect(panel.getByText('Bima is signed out on every device', { exact: false })).toBeVisible()
  await p.reload()
  await expect(p.getByRole('button', { name: 'Sign in' })).toBeVisible()
  await bima.close()
})
