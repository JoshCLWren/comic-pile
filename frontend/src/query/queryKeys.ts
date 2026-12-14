import { queueKeys } from './queueKeys'
import { activityKeys } from './activityKeys'
import { comicVineKeys } from './comicVineKeys'
import { completedKeys } from './completedKeys'
import { customCblKeys } from './customCblKeys'
import { dependencyKeys } from './dependencyKeys'
import { excludedKeys } from './excludedKeys'
import { readerStatsKeys } from './readerStatsKeys'
import { readingGraphKeys } from './readingGraphKeys'
import { rollKeys } from './rollKeys'
import { sessionKeys } from './sessionKeys'
import { threadKeys } from './threadKeys'
import { coversKeys } from './coversKeys'
import { readingPlansKeys } from './readingPlansKeys'
import { cblSourcesKeys } from './cblSourcesKeys'
import { tagsKeys } from './tagsKeys'
import { crossoverKeys } from './crossoverKeys'
import { creatorKeys, creatorsKeys } from './creatorsKeys'
import { preferencesKeys } from './preferencesKeys'
import { releasesKeys } from './releasesKeys'
import { searchKeys } from './searchKeys'
import { issueDuplicateReconciliationKeys } from './issueDuplicateReconciliationKeys'
import { demoKeys } from './demoKeys'
import { readingOrdersKeys } from './readingOrdersKeys'
import { readerContextKeys } from './readerContextKeys'
import { issueCardsKeys } from './issueCardsKeys'
import { undoKeys } from './undoKeys'
import { continuityCorrectionKeys } from './continuityCorrectionKeys'

export type { QueuePageKeyOptions, QueueSort } from './queueKeys'
export type { CompletedPageKeyOptions } from './completedKeys'
export type { ExcludedPageKeyOptions } from './excludedKeys'
export type { ThreadIssuePageKeyOptions } from './threadKeys'

export const queryKeys = {
  queue: queueKeys,
  excluded: excludedKeys,
  completed: completedKeys,
  session: sessionKeys,
  activity: activityKeys,
  readerStats: readerStatsKeys,
  roll: rollKeys,
  demo: demoKeys,
  thread: threadKeys,
  dependencies: dependencyKeys,
  readingOrders: readingOrdersKeys,
  comicVine: comicVineKeys,
  readerContext: readerContextKeys,
  issueCards: issueCardsKeys,
  covers: coversKeys,
  readingPlans: readingPlansKeys,
  cblSources: cblSourcesKeys,
  readingGraph: readingGraphKeys,
  customCBLs: customCblKeys,
  tags: tagsKeys,
  crossover: crossoverKeys,
  creator: creatorKeys,
  undo: undoKeys,
  creators: creatorsKeys,
  continuityCorrection: continuityCorrectionKeys,
  preferences: preferencesKeys,
  releases: releasesKeys,
  search: searchKeys,
  issueDuplicateReconciliation: issueDuplicateReconciliationKeys,
} as const
