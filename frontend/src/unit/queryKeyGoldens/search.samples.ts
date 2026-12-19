import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.search, {
  threads: [(keys) => keys.threads('active', '  Saga  '), (keys) => keys.threads('completed', 'Saga')],
  readingLists: [(keys) => keys.readingLists('  Crisis  ')],
  creators: [(keys) => keys.creators('  Moore  ')],
})
