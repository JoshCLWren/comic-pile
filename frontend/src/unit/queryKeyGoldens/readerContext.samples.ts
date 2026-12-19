import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.readerContext, {
  detail: [(keys) => keys.detail(12)],
})
