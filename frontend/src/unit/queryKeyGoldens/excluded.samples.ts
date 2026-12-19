import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.excluded, {
  list: [(keys) => keys.list({ search: '  Saga  ', sort: 'created', pageSize: 25 })],
  page: [
    (keys) => keys.page({ search: '   ', sort: 'position', pageSize: 25 }),
    (keys) => keys.page({ search: '  Saga  ', sort: 'alphabetical', pageToken: 'page-2', pageSize: 50 }),
  ],
  memberStatus: [(keys) => keys.memberStatus([9, 3, 9])],
})
