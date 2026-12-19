import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.releases, {
  list: [(keys) => keys.list({ pageSize: 25 })],
  page: [(keys) => keys.page({ offset: 25, limit: 25 })],
})
