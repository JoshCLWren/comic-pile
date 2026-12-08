import { chromium } from '@playwright/test'

const url = process.argv[2] ?? 'http://127.0.0.1:4174/'
const out = process.argv[3] ?? '/tmp/opencode/shots/dice-after.png'
const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 1280, height: 900 } })
await page.goto(url, { waitUntil: 'networkidle' })
await page.waitForTimeout(2500)
await page.screenshot({ path: out, fullPage: false })
await browser.close()
console.log('saved', out)
