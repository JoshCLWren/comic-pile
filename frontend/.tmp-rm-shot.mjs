import { chromium } from '@playwright/test'

const base = process.argv[2] ?? 'http://127.0.0.1:4175'
const prefix = process.argv[3] ?? 'after'
const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 900, height: 480 } })
await page.route('**/api/v2/reading-mode', (route) =>
  route.fulfill({
    status: 200,
    contentType: 'application/json',
    body: JSON.stringify({ bandwidth: null, intent: null, source: null, suggested: true }),
  }),
)
await page.goto(`${base}/readingmode-shot.html`, { waitUntil: 'networkidle' })
await page.waitForTimeout(1200)
await page.screenshot({ path: `/tmp/opencode/shots/launcher-${prefix}.png` })

// Open the quiz through the suggestion's primary action.
await page.getByTestId('reading-mode-suggestion-take').click()
await page.waitForTimeout(800)
await page.getByTestId('quiz-answer-brainpower-easy').click()
await page.waitForTimeout(400)
await page.screenshot({ path: `/tmp/opencode/shots/quiz-${prefix}.png` })
await browser.close()
console.log('saved launcher/quiz', prefix)
