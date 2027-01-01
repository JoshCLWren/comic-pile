import { queryKeys } from './queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.roll, {
  snoozedSeriesCovers: [(keys) => keys.snoozedSeriesCovers([9, 3, 9])],
  issueCards: [(keys) => keys.issueCards([9, 3, 9])],
  resultView: [(keys) => keys.resultView(401)],
  readNext: [(keys) => keys.readNext(401)],
})
