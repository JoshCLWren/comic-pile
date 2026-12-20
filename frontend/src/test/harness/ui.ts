import { type Page, type Locator, expect } from '@playwright/test';

type Violation = {
  id: string;
  description: string;
  impact?: string | null;
  nodes: Array<{ target: unknown[] }>;
};

/**
 * The 390px phone contract for a recovery target: the actionable target stays
 * at least 44px tall while the explanatory copy beside it stays visible.
 */
export async function expectPhoneTouchTarget(target: Locator, explanation: Locator): Promise<void> {
  await expect(target).toBeVisible()
  await expect(explanation).toBeVisible()
  const box = await target.boundingBox()
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
}

export async function setRangeInput(page: Page, selector: string, value: string): Promise<void> {
  await page.evaluate(
    ({ selector, value }) => {
      // SAFETY: the selector matches only the control the component rendered
      const input = document.querySelector(selector) as HTMLInputElement;
      if (input) {
        input.value = value;
        input.dispatchEvent(new Event('input', { bubbles: true }));
        input.dispatchEvent(new Event('change', { bubbles: true }));
      }
    },
    { selector, value }
  );
}

export function formatA11yViolations(violations: Violation[]): string {
  if (violations.length === 0) return '';
  return violations
    .map((v) => `  - ${v.id}: ${v.description} (impact: ${v.impact})\n    Targets: ${v.nodes.map((n) => n.target.map(String).join(', ')).join('; ')}`)
    .join('\n');
}
