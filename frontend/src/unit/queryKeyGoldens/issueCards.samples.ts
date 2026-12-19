import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.issueCards, {
  list: [(keys) => keys.list([9, 3, 9, 3])],
})
