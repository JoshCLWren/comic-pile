import { queryKeys } from '../../query/queryKeys'
import { defineKeySamples } from './defineKeySamples'

export default defineKeySamples(queryKeys.thread, {
  potentialDuplicates: [
    (keys) => keys.potentialDuplicates({ title: '  Saga  ' }),
    (keys) => keys.potentialDuplicates({ title: 'Saga', comicvine_volume_id: 41, exclude_thread_id: 7 }),
  ],
  summary: [(keys) => keys.summary(7)],
  detail: [(keys) => keys.detail(7)],
  issuePages: [(keys) => keys.issuePages(7)],
  nextUnreadIssue: [(keys) => keys.nextUnreadIssue(7)],
  manualIssue: [(keys) => keys.manualIssue(12)],
  directReadBrowse: [(keys) => keys.directReadBrowse(7)],
  issuePagesPaged: [(keys) => keys.issuePagesPaged(7)],
  issuePagesAll: [(keys) => keys.issuePagesAll(7)],
  issueCreators: [(keys) => keys.issueCreators(7)],
  issuePage: [
    (keys) => keys.issuePage(7, { pageSize: 30 }),
    (keys) => keys.issuePage(7, { pageToken: 'issues-2', pageSize: 15, status: 'unread' }),
  ],
})
