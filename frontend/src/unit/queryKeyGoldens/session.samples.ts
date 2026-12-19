import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.session, {
  list: [(keys) => keys.list({ pageSize: 20 })],
  detail: [(keys) => keys.detail(9)],
  snapshots: [(keys) => keys.snapshots(9), (keys) => keys.snapshots('current')],
})
