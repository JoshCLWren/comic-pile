import type { TestInfo } from '@playwright/test';

export type BrowserFailureCategory = 'console' | 'pageerror' | 'requestfailed';

export type BrowserFailure = {
  category: BrowserFailureCategory;
  message: string;
};

export type ExpectedBrowserFailure = {
  category: BrowserFailureCategory;
  message: string;
};

function isExpectedAnonymousAuthProbe(message: string): boolean {
  // Console logs print the request pathname (e.g. `/v2/auth/me`) while
  // requestfailed entries print the full URL (`.../api/v2/auth/me`), so strip
  // the optional `/api` mount prefix from the message and probe paths before matching.
  const anonymousProbePaths = [
    '/v2/auth/me',
    '/v2/auth/refresh',
    '/threads/',
    '/v2/dependencies/blocked',
  ];
  const normalizedMessage = message.replace(/\/api(?=\/)/g, '');
  const normalizedProbePaths = anonymousProbePaths.map((path) => path.replace(/\/api(?=\/)/g, ''));
  return normalizedProbePaths.some(
    (path) => normalizedMessage.includes(path) || normalizedMessage.includes(path.replace(/^\//, '')),
  ) && (message.includes('401') || message.includes('due to access control checks'));
}

function isExpectedBrowserNoise(message: string): boolean {
  const isExternalFontFailure = (
    message.includes('fonts.googleapis.com')
    || message.includes('fonts.gstatic.com')
  ) && (
    message.includes('404')
    || message.includes('Failed to load resource')
    || message.includes('downloadable font: download failed')
  );

  return (
    (message.includes('GPU stall due to ReadPixels') && message.includes('GL Driver Message'))
    || message.includes("Couldn't load preload assets")
    || (message.includes('Network Error') && message.includes('/assets/'))
    || message.includes('Failed to fetch user: Error @')
    || message.includes('Failed to rate thread: Network error. Please check your connection and try again.')
    || message.includes('Failed to snooze thread: Network error. Please check your connection and try again.')
    || isExternalFontFailure
    || message.includes('downloadable font: download failed')
    || message.includes('This site appears to use a scroll-linked positioning effect.')
    // Playwright's Firefox (Juggler) protocol layer warns about its own
    // forced layout before page load; the warning originates in
    // chrome://juggler, not in application code.
    || (message.includes('chrome://juggler/') && message.includes('Layout was forced before the page was fully loaded'))
    || (message.includes('XMLHttpRequest cannot load') && message.includes('due to access control checks.'))
    || message.includes('TypeError: Importing a module script failed.')
    || message.includes('Unable to preload CSS for /assets/')
    || message.includes('WARNING: Too many active WebGL contexts. Oldest context will be lost.')
    || message.includes('There are too many active WebGL contexts on this page, the oldest context will be lost.')
    || message.includes('THREE.WebGLRenderer: A WebGL context could not be created.')
    || message.includes('THREE.WebGLRenderer: Error creating WebGL context.')
    || message.includes('WebGL initialization failed: Error')
    || message.includes('Failed to create WebGL context: WebGL creation failed:')
  );
}

export async function assertBrowserHealth(
  testInfo: TestInfo,
  consoleMessages: string[],
  pageErrors: string[],
  failedRequests: string[],
  allowExpectedBrowserFailures: { isAllowed: (failure: BrowserFailure) => boolean },
): Promise<void> {
  const unexpectedConsoleMessages = consoleMessages.filter(
    (message) => !isExpectedAnonymousAuthProbe(message) && !isExpectedBrowserNoise(message),
  );
  const unexpectedPageErrors = pageErrors.filter(
    (message) => !isExpectedAnonymousAuthProbe(message) && !isExpectedBrowserNoise(message),
  );
  const browserFailures: BrowserFailure[] = [
    ...unexpectedConsoleMessages.map((message) => ({ category: 'console' as const, message })),
    ...unexpectedPageErrors.map((message) => ({ category: 'pageerror' as const, message })),
    ...failedRequests.map((message) => ({ category: 'requestfailed' as const, message })),
  ];
  const failures = browserFailures.flatMap((failure) =>
    !allowExpectedBrowserFailures.isAllowed(failure)
      ? [`${failure.category}: ${failure.message}`]
      : [],
  );

  if (failures.length === 0) {
    return;
  }

  await testInfo.attach('browser-health-failures', {
    body: failures.join('\n'),
    contentType: 'text/plain',
  });
  throw new Error(`Browser health checks failed:\n${failures.join('\n')}`);
}
