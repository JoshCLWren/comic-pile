import { queryKeys } from './queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.releases, {
  list: [(keys) => keys.list({ pageSize: 25 })],
})
