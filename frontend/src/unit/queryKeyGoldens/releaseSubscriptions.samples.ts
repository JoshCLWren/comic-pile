import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.releaseSubscriptions, {
  sources: [(keys) => keys.sources(4)],
  candidates: [(keys) => keys.candidates(4)],
  threadFollow: [(keys) => keys.threadFollow(4)],
})
