import { queryKeys } from './queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.metron, {
  issueFacts: [(keys) => keys.issueFacts(12)],
})
