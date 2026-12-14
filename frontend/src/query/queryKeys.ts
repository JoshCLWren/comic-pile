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
import { cblSourcesKeys } from './cblSourcesKeys'
import { tagsKeys } from './tagsKeys'
import { creatorKeys, creatorsKeys } from './creatorsKeys'
import { preferencesKeys } from './preferencesKeys'
import { releasesKeys } from './releasesKeys'
import { releaseSubscriptionsKeys } from './releaseSubscriptionsKeys'
import { searchKeys } from './searchKeys'
import { issueDuplicateReconciliationKeys } from './issueDuplicateReconciliationKeys'
import { demoKeys } from './demoKeys'
import { readingOrdersKeys } from './readingOrdersKeys'
import { readerContextKeys } from './readerContextKeys'
import { issueCardsKeys } from './issueCardsKeys'
import { undoKeys } from './undoKeys'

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
  cblSources: cblSourcesKeys,
  readingGraph: readingGraphKeys,
  customCBLs: customCblKeys,
  tags: tagsKeys,
  creator: creatorKeys,
  undo: undoKeys,
  creators: creatorsKeys,
  preferences: preferencesKeys,
  releases: releasesKeys,
  releaseSubscriptions: releaseSubscriptionsKeys,
  search: searchKeys,
  issueDuplicateReconciliation: issueDuplicateReconciliationKeys,
} as const
