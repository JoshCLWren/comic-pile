import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.queue, {
  list: [
    (keys) => keys.list({ sort: 'position', pageSize: 25 }),
    (keys) => keys.list({ search: '  Batman  ', sort: 'alphabetical', browse: 'unmapped', pageSize: 50 }),
  ],
  page: [
    (keys) => keys.page({ search: '   ', sort: 'position', pageSize: 25 }),
    (keys) => keys.page({ search: '  Batman  ', sort: 'alphabetical', pageToken: 'page-2', pageSize: 50, browse: 'unmapped' }),
  ],
})
