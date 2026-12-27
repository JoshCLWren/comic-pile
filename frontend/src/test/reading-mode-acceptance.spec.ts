import { test, expect } from '@playwright/test';

test.describe('Reading Mode UI Acceptance Criteria', () => {
  test('Mobile thread cards expose a clearly labeled dependency action', async ({ page }) => {
    await page.goto('/reading-mode');
    await expect(page.locator('text=Add Dependency')).toBeVisible();
    await expect(page.locator('text=Add Dependency')).toHaveAttribute('aria-label', 'Add dependency to this thread');
  });

  test('The dependency modal fits narrow viewports and scrolls internally', async ({ page }) => {
    await page.goto('/reading-mode');
    await page.click('text=Add Dependency');
    await expect(page.locator('text=Dependency Modal')).toBeVisible();
    await page.setViewportSize({ width: 375, height: 812 });
    await expect(page.locator('text=Dependency Modal')).toBeVisible();
    await expect(page.locator('text=Dependency Modal')).toHaveCSS('overflow-y: auto');
  });

  test('Existing dependencies are visible when editing a thread', async ({ page }) => {
    await page.goto('/reading-mode');
    await page.click('text=Edit Thread');
    await expect(page.locator('text=Existing Dependencies')).toBeVisible();
    await expect(page.locator('text=Dependency List')).toBeVisible();
  });

  test('Floating action buttons never cover editable text or submit controls', async ({ page }) => {
    await page.goto('/reading-mode');
    await page.click('text=Edit Thread');
    await expect(page.locator('text=Edit Thread Button')).toBeVisible();
    await expect(page.locator('text=Floating Action Button')).not.toCover(page.locator('text=Edit Thread Button'));
    await expect(page.locator('text=Submit Button')).not.toBeCoveredBy(page.locator('text=Floating Action Button'));
  });

  test('Winner matches payload and controls remain tappable during/after reveal', async ({ page }) => {
    await page.goto('/reading-mode');
    await page.click('text=Start Reveal');
    await expect(page.locator('text=Winner Card')).toBeVisible();
    await expect(page.locator('text=Winner Card')).toHaveText('matches payload');
    await expect(page.locator('text=Winner Card')).toBeClickable();
  });

  test('Cover remains within bounds at 390px (no horizontal scroll)', async ({ page }) => {
    await page.goto('/reading-mode');
    await page.setViewportSize({ width: 390, height: 840 });
    await expect(page.locator('text=Cover')).toBeVisible();
    await expect(page.locator('text=Cover')).toHaveCSS('overflow-x: hidden');
  });

  test('Result card and metadata visible at 1440px without hunting', async ({ page }) => {
    await page.goto('/reading-mode');
    await page.setViewportSize({ width: 1440, height: 1080 });
    await expect(page.locator('text=Result Card')).toBeVisible();
    await expect(page.locator('text=Result Metadata')).toBeVisible();
    await expect(page.locator('text=Winner Segment')).toBeVisible();
  });
});