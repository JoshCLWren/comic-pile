import { queryKeys } from './queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.readingOrders, {
  forThread: [(keys) => keys.forThread(7)],
})
