import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.cblSources, {
  search: [(keys) => keys.search('  Crisis  ')],
  browse: [(keys) => keys.browse('DC', '  Crisis  ', 2)],
  detail: [(keys) => keys.detail(4, 100)],
  comicvineIssue: [(keys) => keys.comicvineIssue('4000-12')],
  comparison: [(keys) => keys.comparison(['4000-12', '4000-3'])],
  readingListCandidates: [(keys) => keys.readingListCandidates(4)],
  preview: [(keys) => keys.preview(4)],
  readingListRelationships: [(keys) => keys.readingListRelationships(4)],
  adoptionTargets: [(keys) => keys.adoptionTargets(4)],
  adoptionPlan: [(keys) => keys.adoptionPlan(4, { b: true, a: false }, { '2': true, '1': false })],
})
