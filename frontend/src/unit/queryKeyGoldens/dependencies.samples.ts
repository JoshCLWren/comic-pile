import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.dependencies, {
  readingBoundaries: [(keys) => keys.readingBoundaries([9, 3, 9])],
  forThread: [(keys) => keys.forThread(7)],
  blocking: [(keys) => keys.blocking(7)],
  blockingBatch: [(keys) => keys.blockingBatch([9, 3])],
  connected: [(keys) => keys.connected(7)],
  search: [(keys) => keys.search('  Batman  ')],
  issues: [(keys) => keys.issues(7)],
  recoveryGraph: [(keys) => keys.recoveryGraph(12)],
})
