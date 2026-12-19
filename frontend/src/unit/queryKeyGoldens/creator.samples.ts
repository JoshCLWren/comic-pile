import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.creator, {
  detail: [(keys) => keys.detail('alan-moore', { limit: 20 })],
})
