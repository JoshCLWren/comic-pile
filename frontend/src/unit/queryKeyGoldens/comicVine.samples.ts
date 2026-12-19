import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.comicVine, {
  issueIntelligence: [(keys) => keys.issueIntelligence(12)],
  issueIdentity: [(keys) => keys.issueIdentity(12)],
  seriesMappingPreview: [(keys) => keys.seriesMappingPreview(12, 'comicvine', '4050-41')],
  queueSeriesOrigin: [(keys) => keys.queueSeriesOrigin(7)],
  importStatus: [(keys) => keys.importStatus(41)],
  search: [(keys) => keys.search('  Batman  ', 20), (keys) => keys.search('Batman', 20, 9)],
  page: [(keys) => keys.page('  Batman  ', 40, 20)],
})
