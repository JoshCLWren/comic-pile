import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.affinity, {
  detail: [(keys) => keys.detail(12), (keys) => keys.detail(12, 5)],
})
