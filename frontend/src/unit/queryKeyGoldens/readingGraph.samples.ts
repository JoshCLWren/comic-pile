import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.readingGraph, {
  preview: [(keys) => keys.preview(4, [3, 1, 2], { b: 'skip', a: 'adopt' })],
})
