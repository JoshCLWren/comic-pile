import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.activity, {
  list: [
    (keys) => keys.list({ pageSize: 25 }),
    (keys) => keys.list({
      pageSize: 25,
      filters: { q: '  Saga  ', series: 'Saga', type: 'read', dateFrom: '2026-01-01', dateTo: '2026-01-31' },
    }),
  ],
})
