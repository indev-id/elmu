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

test('an admin picks a provider from the list, checks it and tries it, then uses it', async ({ page }) => {
  // People leads to Settings, where every provider is listed with whether it is set up and in use.
  await page.goto('/people')
  await expect(page.getByText('Company sign-in')).toBeVisible()
  await page.getByRole('link', { name: 'Set up in Settings' }).click()
  await expect(page.getByRole('heading', { name: 'Sign-in', exact: true })).toBeVisible()
  const list = page.getByRole('list', { name: 'Providers' })
  for (const name of ['Google', 'Microsoft', 'Okta', 'Other provider']) await expect(list.getByRole('link', { name: `${name}: not set up` })).toBeVisible()
  await list.getByRole('link', { name: 'Other provider: not set up' }).click()
  await expect(page.getByRole('heading', { name: /^Other provider/ })).toBeVisible()
  await expect(page.getByText('http://elmu:3568/auth/sso/callback').first()).toBeVisible()

  // A wrong issuer, then a wrong secret, are caught by the check.
  await page.getByLabel('Issuer').fill('http://sso:9100/wrong')
  await page.getByLabel('Client ID').fill('elmu')
  await page.getByLabel('Client secret').fill('not-the-secret')
  await page.getByRole('button', { name: 'Check these' }).click()
  const results = page.getByRole('list', { name: 'Check results' })
  await expect(results).toContainText('sso:9100/wrong')
  await page.getByLabel('Issuer').fill('http://sso:9100')
  await page.getByRole('button', { name: 'Check these' }).click()
  await expect(results).toContainText('Found the provider at http://sso:9100.')
  await expect(results).toContainText('The provider did not accept the client ID and secret.')
  await page.getByLabel('Client secret').fill('e2e+sso/secret=1')
  await page.getByRole('button', { name: 'Check these' }).click()
  await expect(results).toContainText('The provider accepted the client ID and secret.')

  await page.getByRole('button', { name: /^Anyone at your company/ }).click()
  await page.getByLabel('Email domains').fill('lumen.example')
  await page.getByLabel('Name on the button').fill('Lumen')
  await expect(page.getByText('Continue with Lumen')).toBeVisible()

  // Trying it signs in at the provider in a small window, and signs no one in to Elmu.
  const popup = page.waitForEvent('popup')
  await page.getByRole('button', { name: 'Try signing in' }).click()
  await atProvider(await popup, 'tester@lumen.example')
  await expect(page.getByRole('status').filter({ hasText: 'Signing in works.' })).toContainText('Their email is at lumen.example, so they would join as a member.')
  expect((await call(page, '/people', undefined, 'GET')).body.people.some((p: { email: string }) => p.email === 'tester@lumen.example')).toBe(false)

  await page.getByRole('button', { name: 'Save and use it' }).click()
  await expect(page.getByText('Saved. People now sign in with Other provider.')).toBeVisible()
  await page.getByRole('link', { name: 'Sign-in', exact: true }).click()
  await expect(list.getByRole('link', { name: 'Other provider: in use' })).toContainText('Continue with Lumen')
  await expect(list.getByRole('link', { name: 'Google: not set up' })).toBeVisible()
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
  // Her panel shows the account she linked, and the admin can remove it, which signs her out.
  const d = page.getByRole('dialog')
  const ways = d.getByRole('list', { name: 'Ways to sign in' })
  await expect(ways).toContainText('No password here.')
  await expect(ways).toContainText('dewi.lestari@lumen.example · linked')
  await expect(d.getByText('Dewi has not connected any AI apps.')).toBeVisible()
  await d.getByRole('button', { name: 'Remove…' }).click()
  await d.getByRole('button', { name: 'Remove and sign Dewi out' }).click()
  await expect(d.getByText('Company account is no longer linked.')).toBeVisible()
  await expect(ways).not.toContainText('dewi.lestari@lumen.example')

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
  await page.goto('/settings/sign-in')
  expect((await call(page, '/people', { email: 'tari@trailhead.example', role: 'member', sources: [], password: 'a-password-for-tari-1' })).status).toBe(200)
  await page.getByRole('switch', { name: /Only admins use passwords/ }).check({ force: true })
  await expect(page.getByRole('switch', { name: /Only admins use passwords/ })).toBeChecked()
  expect((await call(page, '/sso', undefined, 'GET')).body.admin_passwords_only).toBe(true)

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

test('a second provider set up takes over when switched to, and switching back restores the first', async ({ page, browser }) => {
  await page.goto('/settings/sign-in')
  expect((await call(page, '/sso/providers/okta', { issuer: 'http://sso:9100', client_id: 'elmu', secret: 'e2e+sso/secret=1', label: 'Lumen Okta', role: 'member' }, 'PUT')).status).toBe(200)
  await page.reload()
  const list = page.getByRole('list', { name: 'Providers' })
  await expect(list.getByRole('link', { name: 'Okta: set up' })).toBeVisible()
  await page.getByRole('button', { name: 'Switch to Okta' }).click()
  await expect(page.getByText('People now sign in with Okta.')).toBeVisible()
  await expect(list.getByRole('link', { name: 'Okta: in use' })).toBeVisible()
  await expect(list.getByRole('link', { name: 'Other provider: set up' })).toBeVisible()
  const p = await stranger(browser)
  await p.goto('/')
  await expect(p.getByRole('link', { name: 'Continue with Lumen Okta' })).toBeVisible()
  await p.context().close()
  await page.getByRole('button', { name: 'Switch to Other provider' }).click()
  await expect(list.getByRole('link', { name: 'Other provider: in use' })).toBeVisible()
})

test('stopping company sign-in takes the button away', async ({ page, browser }) => {
  await page.goto('/settings/sign-in')
  await page.getByRole('button', { name: 'Stop using' }).click()
  await page.getByRole('button', { name: 'Stop using Other provider' }).click()
  await expect(page.getByText('Company sign-in is off. Everyone signs in with a password.')).toBeVisible()
  const p = await stranger(browser)
  await p.goto('/')
  await expect(p.getByLabel('Password', { exact: true })).toBeVisible()
  await expect(p.getByRole('link', { name: /Continue with/ })).toHaveCount(0)
  await p.context().close()
})
