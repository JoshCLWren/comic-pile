import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.completed, {
  list: [(keys) => keys.list({ sort: 'created', pageSize: 25 })],
  page: [
    (keys) => keys.page({ search: '   ', sort: 'created', pageSize: 25 }),
    (keys) => keys.page({ search: '  Saga  ', sort: 'created', pageToken: 'page-2', pageSize: 50 }),
  ],
})
