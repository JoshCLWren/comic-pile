import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.readingOrders, {
  forThread: [(keys) => keys.forThread(7)],
})
