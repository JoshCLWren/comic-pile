/**
 * Shared Playwright helpers for the E2E specs.
 *
 * Each helper lives in a small module under `./harness/`, one file per area.
 * This file re-exports them so that every existing `./helpers` import keeps
 * working. New helpers go in the harness module for their area.
 */
export { queueCardMentionsTitle } from './queueCardTitle';
export { readAppScrollState, readQueueViewport, scrollAppTo, scrollAppUntil } from './appScroll';
export type { AppScrollState, QueueViewportSnapshot } from './appScroll';

export {
  authHeaders,
  cleanupTestUser,
  generateTestUser,
  getAuthToken,
  isAuthResponse,
  loginUser,
  registerUser,
  setupAuthenticatedPage,
} from './harness/auth';
export { expectDefined, findByIssueNumber, findByTitle } from './harness/lookup';
export {
  gotoQueue,
  openTypedAddSeriesForm,
  queueThreadTitle,
  waitForQueueReady,
  waitForThreadInQueue,
} from './harness/queue';
export { startRequestLedger } from './harness/requestLedger';
export type { RequestLedger } from './harness/requestLedger';
export {
  dismissRollNudgeIfPresent,
  gotoRollPage,
  rollPoolThreadByTitle,
  submitRatingAndWaitForRateResponse,
  waitForRollPageReady,
} from './harness/roll';
export { SELECTORS } from './harness/selectors';
export {
  clickThreadAction,
  createThread,
  extractThreadsFromResponse,
  getFirstIssueId,
  openThreadActions,
  waitForEditThreadModal,
} from './harness/threads';
export { expectPhoneTouchTarget, formatA11yViolations, setRangeInput } from './harness/ui';
