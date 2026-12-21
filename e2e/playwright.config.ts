import { defineConfig } from '@playwright/test'

// The flows build on each other (setup first, then asking, sharing and people), so they run in order.
export default defineConfig({
  testDir: 'tests',
  fullyParallel: false,
  workers: 1,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  retries: 0,
  reporter: [['list']],
  use: { baseURL: process.env.ELMU_URL ?? 'http://localhost:3568', trace: 'retain-on-failure', viewport: { width: 1280, height: 860 } },
})
