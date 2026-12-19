import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.covers, {
  ambient: [(keys) => keys.ambient(5)],
  issue: [(keys) => keys.issue(12)],
})
