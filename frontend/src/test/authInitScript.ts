import type { Page } from '@playwright/test'

/**
 * Installs the authenticated storage state on every navigation.
 *
 * Clearing and installing the token stay in one init script: Playwright does
 * not guarantee the execution order of separately registered init scripts.
 *
 * The clear is an auth reset only. It must not wipe browser-owned Roll
 * pending selections (`comicpile:roll-pending-selection:*`, see
 * state/rollPendingSelection.ts): those records are designed to survive
 * reloads, and this script runs on every navigation — including a spec's own
 * full-page reloads such as `gotoQueue()` after a roll. Wiping them made the
 * Queue read no pending thread after the reload.
 */
export async function installAuthenticatedInitScript(
  page: Page,
  accessToken: string,
): Promise<void> {
  await page.addInitScript((token: string) => {
    if (window.location.protocol !== 'http:' && window.location.protocol !== 'https:') return;
    const pendingSelectionPrefix = 'comicpile:roll-pending-selection:';
    const pendingSelectionEntries: Array<[string, string]> = [];
    for (let index = 0; index < localStorage.length; index++) {
      const key = localStorage.key(index);
      if (!key?.startsWith(pendingSelectionPrefix)) continue;
      const value = localStorage.getItem(key);
      if (value !== null) pendingSelectionEntries.push([key, value]);
    }
    localStorage.clear();
    for (const [key, value] of pendingSelectionEntries) {
      localStorage.setItem(key, value);
    }
    localStorage.setItem('auth_token', token);
    // SAFETY: the api client reads this global token slot, which the test sets and clears directly
    (window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }).__COMIC_PILE_ACCESS_TOKEN = token;
  }, accessToken);
}
