import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.customCBLs, {
  overlaps: [(keys) => keys.overlaps(4)],
  definition: [(keys) => keys.definition(4)],
  sharedDefinitionForList: [(keys) => keys.sharedDefinitionForList(4)],
  reader: [(keys) => keys.reader(4)],
  detail: [(keys) => keys.detail(4)],
  replacementPreview: [(keys) => keys.replacementPreview(4, 8)],
  replacementUndo: [(keys) => keys.replacementUndo(4)],
  issueSearch: [(keys) => keys.issueSearch('  Crisis  ')],
  threadMemberships: [(keys) => keys.threadMemberships([9, 3, 9]), (keys) => keys.threadMemberships([9, 3], 4)],
  abandonmentPreview: [(keys) => keys.abandonmentPreview(4)],
  abandonments: [(keys) => keys.abandonments(4)],
})
