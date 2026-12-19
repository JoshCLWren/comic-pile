import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.creators, {
  list: [(keys) => keys.list({ search: 'Moore', sort: 'name', limit: 20, minRatings: 2 })],
  showcasePage: [(keys) => keys.showcasePage('showcase-2')],
  summaries: [(keys) => keys.summaries(['b', 'a'])],
  compare: [(keys) => keys.compare(['b', 'a'])],
  metric: [
    (keys) => keys.metric('alan-moore', 'rating'),
    (keys) => keys.metric('alan-moore', 'role', { role: 'writer', page: 2, pageSize: undefined }),
  ],
  ratingDistribution: [(keys) => keys.ratingDistribution('alan-moore', '4', { page: 1 })],
  roleStats: [(keys) => keys.roleStats('alan-moore', 'writer')],
  seriesStats: [(keys) => keys.seriesStats('alan-moore', 'watchmen', { pageSize: 10 })],
  seriesIssues: [(keys) => keys.seriesIssues('alan-moore', 'watchmen')],
})
