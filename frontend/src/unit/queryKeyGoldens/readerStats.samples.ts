import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.readerStats, {
  range: [(keys) => keys.range({ days: 30, timezone: 'America/Chicago' })],
})
