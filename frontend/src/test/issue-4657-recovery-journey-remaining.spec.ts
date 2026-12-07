/**
 * Issue #6160: the synthetic-fixture Playwright journeys for the remaining
 * issue #4657 recovery flows.
 *
 * Three recovery journeys drive the real router and the real navigation on
 * synthetic fixtures only: no real title, issue id or account identifier
 * appears anywhere in this spec. Each journey starts on the surface where the
 * problem shows up, follows the named recovery control, acts on the shared
 * recovery surface it deep-links to, and proves the reader lands back on the
 * originating surface with correct Roll eligibility and unchanged authored
 * order. Keyboard-only operation and the 390px phone width are asserted for
 * every recovery target.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { authHeaders, createThread, expectPhoneTouchTarget, getFirstIssueId, waitForQueueReady } from './helpers'
import {
  activateRecoveryLinkByKeyboard,
  assertRollOffersFace,
  availableBoundary,
  blockedRecoveryBoundary,
  createRecoveryJourneyState,
  syntheticIssueCard,
  SYNTHETIC_LIST_NAME,
  SYNTHETIC_SERIES,
} from './recoveryJourneyFixtures'
import { installRecoveryJourneyApi, installSyntheticRollPool } from './recoveryJourneyApi'

const PHONE = { width: 390, height: 844 }

