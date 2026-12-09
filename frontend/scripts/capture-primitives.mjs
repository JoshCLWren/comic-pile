import { mkdir } from 'node:fs/promises'
import { chromium } from '@playwright/test'

const phase = process.argv[2]
if (phase !== 'before' && phase !== 'after') throw new Error('Usage: capture-primitives.mjs before|after')
const output = new URL(`../test-results/deslopify-6453/`, import.meta.url).pathname
await mkdir(output, { recursive: true })
const browser = await chromium.launch({ executablePath: '/usr/bin/chromium', headless: true, args: ['--no-sandbox'] })
const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 1 })
const base = 'http://127.0.0.1:4179/primitives-visual.html'

await page.goto(`${base}?view=migration`)
await page.getByRole('dialog').waitFor()
await page.getByLabel(/Last Issue Read/).fill('2')
await page.getByLabel(/Total Issues/).fill('5')
await page.screenshot({ path: `${output}migration-${phase}.png`, fullPage: true })

await page.goto(`${base}?view=menu`)
await page.getByRole('button', { name: 'Series actions' }).click()
await page.getByRole('menu').waitFor()
await page.screenshot({ path: `${output}position-menu-${phase}.png`, fullPage: true })

await page.goto(`${base}?view=loading`)
await page.getByRole('status').waitFor()
await page.screenshot({ path: `${output}loading-${phase}.png`, fullPage: true })

await page.goto(`${base}?view=degraded`)
await page.getByRole('alert').waitFor()
await page.waitForTimeout(350)
await page.screenshot({ path: `${output}degraded-${phase}.png`, fullPage: true })

await page.goto(`${base}?view=tooltip`)
await page.getByRole('button', { name: 'Reading progress' }).hover()
await page.getByText('Reading progress is updated after you finish an issue.').waitFor()
await page.screenshot({ path: `${output}tooltip-${phase}.png`, fullPage: true })

await page.goto(`${base}?view=overflow`)
await page.getByRole('button', { name: 'Comic corrections' }).click()
await page.getByRole('menu').waitFor()
await page.screenshot({ path: `${output}overflow-menu-${phase}.png`, fullPage: true })

await browser.close()
console.log(`Captured ${phase} screenshots in ${output}`)
