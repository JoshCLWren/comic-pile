/**
 * Issue #6044: real comic-faced Three.js solids.
 *
 * The devtools dice playground is the supported local fixture surface: it uses
 * the production Dice3D renderer and authoritative one-based face mapping with
 * deterministic cover data, without touching owner data or adding a production
 * flag. Each case captures the actual WebGL canvas so the texture, crop and
 * winner orientation can be inspected as pixels rather than inferred from DOM.
 */
import { expect, test, type Page } from '@playwright/test'
import path from 'node:path'

interface FixtureCase {
  name: string
  sides: number
  face: number
  pool?: 'full' | 'partial' | 'missing' | 'zero' | 'empty'
  expectedIssueId: string
  expectedState: 'art' | 'missing-art' | 'unused'
}

const FIXTURE_CASES: FixtureCase[] = [
  { name: 'd2-face-1-front', sides: 2, face: 1, expectedIssueId: '1001', expectedState: 'art' },
  { name: 'd2-face-2-back', sides: 2, face: 2, expectedIssueId: '1002', expectedState: 'art' },
  { name: 'd4-face-1', sides: 4, face: 1, expectedIssueId: '1001', expectedState: 'art' },
  { name: 'd6-face-4', sides: 6, face: 4, expectedIssueId: '1004', expectedState: 'art' },
  { name: 'd8-face-1', sides: 8, face: 1, expectedIssueId: '1001', expectedState: 'art' },
  { name: 'd10-face-7', sides: 10, face: 7, expectedIssueId: '1007', expectedState: 'art' },
  { name: 'd12-face-1', sides: 12, face: 1, expectedIssueId: '1001', expectedState: 'art' },
  { name: 'd20-face-17', sides: 20, face: 17, expectedIssueId: '1017', expectedState: 'art' },
  {
    name: 'partial-d12-unused-face-9',
    sides: 12,
    face: 9,
    pool: 'partial',
    expectedIssueId: '',
    expectedState: 'unused',
  },
  {
    name: 'missing-d6-face-1',
    sides: 6,
    face: 1,
    pool: 'missing',
    expectedIssueId: '1001',
    expectedState: 'missing-art',
  },
  {
    name: 'zero-issue-d6-face-1',
    sides: 6,
    face: 1,
    pool: 'zero',
    expectedIssueId: '0',
    expectedState: 'art',
  },
  {
    name: 'empty-d20-face-1',
    sides: 20,
    face: 1,
    pool: 'empty',
    expectedIssueId: '',
    expectedState: 'unused',
  },
]

async function captureFixture(page: Page, fixture: FixtureCase): Promise<void> {
  const params = new URLSearchParams({
    fixture: 'art',
    sides: String(fixture.sides),
    face: String(fixture.face),
    pool: fixture.pool ?? 'full',
    stage: 'large',
  })
  await page.goto(`/dice-playground.html?${params.toString()}`)

  const dieRoot = page.locator('[data-testid="dice-playground-canvas"] .dice-3d[data-art-ready]')
  await expect(dieRoot).toHaveAttribute('data-art-ready', 'true')
  await expect(page.getByTestId('dice-3d-fallback')).toHaveCount(0)

  const identity = page.getByTestId('fixture-identity')
  await expect(identity).toHaveAttribute('data-die-face', String(fixture.face))
  await expect(identity).toHaveAttribute('data-issue-id', fixture.expectedIssueId)
  await expect(identity).toHaveAttribute('data-face-state', fixture.expectedState)
  await expect(page.getByTestId('dice-label')).toHaveText(`d${fixture.sides}`)

  const canvas = page.locator('[data-testid="dice-playground-canvas"] canvas')
  await expect(canvas).toBeVisible()
  const webgl = await canvas.evaluate((element: HTMLCanvasElement) => {
    const context = element.getContext('webgl2') ?? element.getContext('webgl')
    const debugInfo = context?.getExtension('WEBGL_debug_renderer_info')
    return {
      available: context !== null,
      width: element.width,
      height: element.height,
      renderer: debugInfo ? String(context?.getParameter(debugInfo.UNMASKED_RENDERER_WEBGL)) : '',
    }
  })
  expect(webgl.available, `${fixture.name} must use a real WebGL context`).toBe(true)
  expect(webgl.width).toBeGreaterThan(0)
  expect(webgl.height).toBeGreaterThan(0)

  // Cover art is a DOM layer over the canvas (#6104), so capture the whole die.
  await dieRoot.screenshot({
    path: path.resolve(process.cwd(), '../docs/evidence', `issue-6044-${fixture.name}.png`),
  })
}

test.describe('comic-faced Three.js solids (#6044)', () => {
  for (const fixture of FIXTURE_CASES) {
    test(`renders ${fixture.name} with exact identity on a WebGL solid`, async ({ page }) => {
      await captureFixture(page, fixture)
    })
  }
})
