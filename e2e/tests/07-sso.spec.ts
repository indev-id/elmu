import { expect, test, type Browser, type Page } from '@playwright/test'
import { ADMIN, ADMIN_STATE } from './helpers'

// Company sign-in against a stand-in provider (standin-sso.mjs), whose page asks only for an email.
test.use({ storageState: ADMIN_STATE })

const call = (page: Page, path: string, body?: object, method = 'POST') => page.evaluate(async ([path, body, method]) => {
  const r = await fetch(`/api${path}`, { method, headers: { 'x-elmu': '1', 'content-type': 'application/json' }, body: body ? JSON.stringify(body) : undefined })
  return { status: r.status, body: await r.json() }
}, [path, body, method] as const)

/** Signed in as this person. New members see no sources yet, so there is no question box to look for. */
const signedInAs = (p: Page, name: string) => expect(p.getByRole('button', { name: new RegExp(`^${name} .*Account and settings`) })).toBeVisible()

/** A fresh browser, signed out. */
const stranger = async (browser: Browser) => (await browser.newContext({ storageState: { cookies: [], origins: [] } })).newPage()

/** On the provider's page: sign in as this email. */
async function atProvider(p: Page, email: string) {
  await expect(p.getByRole('heading', { name: 'Lumen sign-in' })).toBeVisible()
  await p.getByLabel('Work email').fill(email)
  await p.getByRole('button', { name: 'Sign in' }).click()
}

test('an admin turns on company sign-in, and a wrong issuer is caught first', async ({ page }) => {
  await page.goto('/people')
  await expect(page.getByText('Company sign-in')).toBeVisible()
  await page.getByRole('button', { name: 'Set up' }).click()
  const d = page.getByRole('dialog')
  await d.getByRole('button', { name: 'Other' }).click()
  await expect(d.getByText('http://elmu:3568/auth/sso/callback')).toBeVisible()
  await d.getByLabel('Issuer').fill('http://sso:9100/wrong')
  await d.getByLabel('Client ID').fill('elmu')
  await d.getByLabel('Client secret').fill('e2e+sso/secret=1')
  await d.getByLabel('Name on the button').fill('Lumen')
  await d.getByRole('button', { name: /^Anyone at your company/ }).click()
  await d.getByLabel('Email domains').fill('lumen.example')
  await d.getByRole('button', { name: 'Turn on' }).click()
  await expect(d.getByRole('alert')).toContainText('sso:9100/wrong')
  await d.getByLabel('Issuer').fill('http://sso:9100')
  await d.getByRole('button', { name: 'Turn on' }).click()
  await expect(d).toBeHidden()
  await expect(page.getByText('People sign in with Lumen. Anyone with an email at lumen.example can join as a member.')).toBeVisible()
})

test('an invited person joins with their company account and has no password here', async ({ page, browser }) => {
  await page.goto('/people')
  const { body } = await call(page, '/invites', { emails: 'rina@partner.example', role: 'member', sources: [] })
  const p = await stranger(browser)
  await p.goto(body.links[0].link.replace(/^https?:\/\/[^/]+/, ''))
  await p.getByRole('link', { name: 'Join with Lumen' }).click()
  await atProvider(p, 'rina@partner.example')
  await signedInAs(p, 'Rina')
  await expect(p.getByText('Nothing to ask about yet')).toBeVisible()
  await p.goto('/account')
  await expect(p.getByText('You sign in with your company account, so you have no password here.')).toBeVisible()
  await p.context().close()
})

test('people at the company join on first sign-in, and everyone else is turned away', async ({ page, browser }) => {
  const dewi = await stranger(browser)
  await dewi.goto('/')
  await dewi.getByRole('link', { name: 'Continue with Lumen' }).click()
  await atProvider(dewi, 'dewi.lestari@lumen.example')
  await signedInAs(dewi, 'Dewi Lestari')
  await dewi.context().close()

  await page.goto('/people')
  await expect(page.getByText('Dewi Lestari')).toBeVisible()
  await page.getByText('Dewi Lestari').click()
  await expect(page.getByRole('dialog').getByText('Company sign-in', { exact: true })).toBeVisible()
  await expect(page.getByRole('dialog').getByText('Dewi signs in with your company sign-in and has no password here.', { exact: false })).toBeVisible()

  const other = await stranger(browser)
  await other.goto('/')
  await other.getByRole('link', { name: 'Continue with Lumen' }).click()
  await atProvider(other, 'someone@elsewhere.example')
  await expect(other.getByText('That account is not part of this workspace yet. Ask an admin to invite you.')).toBeVisible()
  await expect(other).toHaveURL(/\/$/)
  // Changing their mind at the provider brings them back too.
  await other.getByRole('link', { name: 'Continue with Lumen' }).click()
  await other.getByRole('button', { name: 'Cancel' }).click()
  await expect(other.getByText('The sign-in was cancelled.')).toBeVisible()
  await other.context().close()
})

test('an existing account signs in through the provider, unless it is turned off', async ({ page, browser }) => {
  // The admin's own account, found by email.
  const alex = await stranger(browser)
  await alex.goto('/')
  await alex.getByRole('link', { name: 'Continue with Lumen' }).click()
  await atProvider(alex, ADMIN.email)
  await expect(alex.getByRole('textbox', { name: 'Ask a question' })).toBeVisible()
  await alex.context().close()

  await page.goto('/people')
  const people = (await call(page, '/people', undefined, 'GET')).body.people as { id: string; email: string }[]
  const dewi = people.find((x) => x.email === 'dewi.lestari@lumen.example')!
  expect((await call(page, `/people/${dewi.id}`, { disabled: true }, 'PATCH')).status).toBe(200)
  const p = await stranger(browser)
  await p.goto('/')
  await p.getByRole('link', { name: 'Continue with Lumen' }).click()
  await atProvider(p, 'dewi.lestari@lumen.example')
  await expect(p.getByText('Your account is turned off. Ask an admin to turn it on.')).toBeVisible()
  await p.context().close()
})

test('with passwords for admins only, members must use the provider', async ({ page, browser }) => {
  await page.goto('/people')
  expect((await call(page, '/people', { email: 'tari@trailhead.example', role: 'member', sources: [], password: 'a-password-for-tari-1' })).status).toBe(200)
  await page.getByRole('button', { name: 'Change' }).click()
  const d = page.getByRole('dialog')
  await d.getByRole('switch', { name: /Only admins use passwords/ }).check({ force: true })
  await d.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByText('Only admins use passwords.')).toBeVisible()

  const p = await stranger(browser)
  await p.goto('/')
  // The password form waits behind a link, for admins.
  await expect(p.getByLabel('Password', { exact: true })).toHaveCount(0)
  await p.getByRole('button', { name: 'Admin? Sign in with a password' }).click()
  await p.getByLabel('Email', { exact: true }).fill('tari@trailhead.example')
  await p.getByLabel('Password', { exact: true }).fill('a-password-for-tari-1')
  await p.getByRole('button', { name: 'Sign in' }).click()
  await expect(p.getByText('Sign in with Lumen instead.')).toBeVisible()
  // An admin's password still works.
  await p.getByLabel('Email', { exact: true }).fill(ADMIN.email)
  await p.getByLabel('Password', { exact: true }).fill(ADMIN.password)
  await p.getByRole('button', { name: 'Sign in' }).click()
  await expect(p.getByRole('textbox', { name: 'Ask a question' })).toBeVisible()
  await p.context().close()
})

test('turning company sign-in off takes the button away', async ({ page, browser }) => {
  await page.goto('/people')
  await page.getByRole('button', { name: 'Change' }).click()
  const d = page.getByRole('dialog')
  await d.getByRole('button', { name: 'Turn off…' }).click()
  await d.getByRole('button', { name: 'Turn off company sign-in' }).click()
  await expect(d).toBeHidden()
  await expect(page.getByRole('button', { name: 'Set up' })).toBeVisible()
  const p = await stranger(browser)
  await p.goto('/')
  await expect(p.getByLabel('Password', { exact: true })).toBeVisible()
  await expect(p.getByRole('link', { name: /Continue with/ })).toHaveCount(0)
  await p.context().close()
})
