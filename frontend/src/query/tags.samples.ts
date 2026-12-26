import { queryKeys } from './queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.tags, {
  list: [(keys) => keys.list(), (keys) => keys.list('  horror  ')],
  detail: [(keys) => keys.detail(3)],
  usage: [(keys) => keys.usage(3)],
  insights: [(keys) => keys.insights(3, 50, null)],
  effective: [(keys) => keys.effective('thread', 7)],
  effectiveForThreadIssues: [(keys) => keys.effectiveForThreadIssues(7)],
})
