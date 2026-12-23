import { expect, test } from '@playwright/test'
import { ADMIN_STATE } from './helpers'

// Connecting BigQuery with a key file, against a stand-in for Google's service, and what SQL Server asks for.
test.use({ storageState: ADMIN_STATE })

const KEY = JSON.stringify({ type: 'service_account', project_id: 'demo', client_email: 'elmu-reader@demo.iam.gserviceaccount.com', private_key: 'not-a-real-key' })

test('BigQuery is connected with a key file, and its size limit is a setting', async ({ page, request }) => {
  const run = async (query: string) => { const r = await request.post('http://bigquery:9050/bigquery/v2/projects/demo/queries', { data: { query, useLegacySql: false } }); expect(r.ok(), await r.text()).toBeTruthy() }
  await run('create or replace table shop.orders (id int64, total numeric, email string)')
  await run("insert into shop.orders values (1, 12.5, 'ann@x.example'), (2, 7, null)")

  await page.goto('/sources/new/bigquery')
  await expect(page.getByRole('button', { name: 'Check connection' })).toBeDisabled()
  const pick = page.locator('input[type=file][accept*=json]')
  await pick.setInputFiles({ name: 'other.json', mimeType: 'application/json', buffer: Buffer.from('{"type":"authorized_user"}') })
  await expect(page.getByText('That is not a service account key')).toBeVisible()
  await pick.setInputFiles({ name: 'key.json', mimeType: 'application/json', buffer: Buffer.from(KEY) })
  await expect(page.getByText('elmu-reader@demo.iam.gserviceaccount.com', { exact: true })).toBeVisible()
  await expect(page.getByText('not-a-real-key')).toHaveCount(0)
  await page.getByLabel('Name people will see').fill('Warehouse')
  await page.getByLabel('Dataset', { exact: true }).fill('shop')
  await page.getByRole('button', { name: 'Check connection' }).click()
  await expect(page.getByText('The account can only read')).toBeVisible()
  await expect(page.getByText(/50 GB read each/)).toBeVisible()
  await page.getByRole('button', { name: 'Save source' }).click()

  await expect(page.getByRole('textbox', { name: 'Source name' })).toHaveValue('Warehouse')
  await page.getByRole('tab', { name: 'Preview' }).click()
  await expect(page.getByText('12.5')).toBeVisible()
  await expect(page.getByRole('cell', { name: 'masked', exact: true })).toBeVisible()
  await expect(page.getByText('ann@x.example')).toHaveCount(0)
  await page.getByRole('tab', { name: 'Connection' }).click()
  await expect(page.getByText('Service account', { exact: true })).toBeVisible()

  await page.goto('/settings/storage')
  await page.getByLabel('Data read for one question').fill('20')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByText('The new limits apply now')).toBeVisible()
})

test('SQL Server says how to make a login that can only read', async ({ page }) => {
  await page.goto('/sources/new/sqlserver')
  await expect(page.getByLabel('Port', { exact: true })).toHaveValue('1433')
  await expect(page.getByText('alter role db_datareader add member elmu_reader')).toBeVisible()
  await page.goto('/sources/new/azure-sql')
  await expect(page.getByText('create user elmu_reader with password')).toBeVisible()
})
