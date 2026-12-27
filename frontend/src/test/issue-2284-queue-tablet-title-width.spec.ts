import { expect, test } from './fixtures';
import { createThread, setupAuthenticatedPage, waitForQueueReady } from './helpers';

/**
 * Queue rows keep titles readable in short, wide rows (#2284, #7827).
 *
 * Regression: each queue row flipped to a fixed desktop horizontal layout at
 * the raw viewport `md` breakpoint even though the 288px sidebar had already
 * consumed most of the tablet width. The title collapsed to roughly one
 * character per line at 800x1094.
 *
 * This spec verifies the rendered contract after #7827 made every row a short,
 * wide, collapsible list item:
 * - at 800x1094 and 1280x900 the title region keeps meaningful width
 * - collapsed rows stay short instead of tall cover cards
 * - no horizontal page overflow is introduced
 * - long titles wrap into a few readable lines rather than hundreds of rows
 */

const VIEWPORTS = [
  { name: 'tablet', width: 800, height: 1094 },
  { name: 'desktop', width: 1280, height: 900 },
] as const;

const LONG_TITLE = 'Ultimate Spider-Man: Total Mayhem vs. the Sinister Six Round Two';

function readQueueGeometry() {
  const title = document.querySelector<HTMLButtonElement>('button[aria-label^="Open "]');
  const titleHeading = title?.querySelector('h3');
  const cards = Array.from(document.querySelectorAll<HTMLElement>('[data-testid="queue-thread-item"]'));
  const titleRect = title?.getBoundingClientRect();
  const headingRect = titleHeading?.getBoundingClientRect();

  return {
    cards: cards.length,
    titleWidth: titleRect?.width ?? 0,
    headingHeight: headingRect?.height ?? 0,
    cardHeights: cards.map((card) => card.getBoundingClientRect().height),
    scrollWidth: document.documentElement.scrollWidth,
    innerWidth: window.innerWidth,
  };
}

test.describe('Queue tablet title width (#2284)', () => {
  for (const viewport of VIEWPORTS) {
    test(`keeps titles readable in short wide rows at ${viewport.width}x${viewport.height}`, async ({ page }) => {
      await setupAuthenticatedPage(page);
      await createThread(page, { title: LONG_TITLE, issues_remaining: 1, total_issues: 1 });
      await createThread(page, { title: 'Short Title', issues_remaining: 1, total_issues: 1 });

      await page.setViewportSize(viewport);
      await page.goto('/queue', { waitUntil: 'domcontentloaded' });
      await waitForQueueReady(page);
      await expect(page.getByTestId('queue-thread-item')).toHaveCount(2);

      const geometry = await page.evaluate(readQueueGeometry);

      // Title must render with meaningful width — 200px is far above the
      // one-character-per-line collapse that produced near-zero width.
      expect(geometry.titleWidth, 'title region must not collapse to near-zero width').toBeGreaterThanOrEqual(200);
      // A few wrapped lines are fine; a one-char-per-line column would be hundreds of px tall.
      expect(geometry.headingHeight, 'title must not wrap character-by-character').toBeLessThanOrEqual(120);
      // Collapsed rows stay short instead of stretching to a tall cover card.
      expect(geometry.cardHeights).toHaveLength(2);
      for (const height of geometry.cardHeights) {
        expect(height, 'collapsed rows must stay short').toBeLessThanOrEqual(140);
      }
      // No horizontal page overflow may be introduced.
      expect(geometry.scrollWidth).toBeLessThanOrEqual(geometry.innerWidth + 1);
    });
  }
});
