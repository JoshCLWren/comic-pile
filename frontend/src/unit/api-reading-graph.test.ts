import { beforeEach, describe, expect, it } from 'vitest'

import {
  createReadingGraphApi,
  type ReadingGraphPreview,
  type ReadingGraphPreviewRequest,
} from '../services/api-reading-graph'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const readingGraphApi = createReadingGraphApi(client)

/**
 * #6505: the prospective graph rides the registered v2 AIP-136 custom method
 * `POST /api/v2/cblSources/{source_id}:previewReadingGraph` on the canonical
 * `cblSources` collection. The kebab v1 graph-preview path the old service
 * used is no longer served, so the exact registered path must be pinned
 * here.
 */
describe('readingGraphApi prospective graph preview (#6504)', () => {
  beforeEach(() => {
    client.post.mockReset()
  })

  it('posts the selection and overlap answers to the registered v2 method', async () => {
    const served: ReadingGraphPreview = {
      source_list_id: 42,
      content_hash: 'hash-42',
      revision_sha: 'rev-42',
      series: [
        {
          comicvine_volume_id: '4050-1987-jli',
          series_name: 'Justice League International',
          year: 1987,
          state: 'continues',
          unread_count: 2,
          rollable_count: 2,
          waiting_count: 0,
          waits_for_issue_ids: [],
        },
      ],
      overlaps: [
        {
          overlap_id: 'jli|mister-miracle',
          continuing_series: {
            comicvine_volume_id: '4050-1987-jli',
            series_name: 'Justice League International',
            year: 1987,
          },
          waiting_series: {
            comicvine_volume_id: '4050-1989-mister-miracle',
            series_name: 'Mister Miracle',
            year: 1989,
          },
          question: 'Should JLI continue while Mister Miracle waits?',
          blocked_issue_ids: [103],
          choices: [
            {
              choice: 'protect_order',
              label: 'Mister Miracle waits; JLI continues',
              detail: 'Keeps the original reading order.',
              rollable_issue_ids: [103],
              waiting_issue_ids: [],
              series: [],
            },
          ],
          selected_choice: null,
        },
      ],
      issues: [
        {
          issue_id: 103,
          series_name: 'Justice League International',
          issue_number: '1',
          comicvine_volume_id: '4050-1987-jli',
          blockers: [],
        },
      ],
      rollable_issue_ids: [103],
      waiting_issue_ids: [],
      cycle_errors: [],
    }
    client.post.mockResolvedValue(served)

    const request: ReadingGraphPreviewRequest = {
      included_positions: [1, 2],
      overlap_choices: [{ overlap_id: 'jli|mister-miracle', choice: 'protect_order' }],
    }
    const result = await readingGraphApi.preview(42, request)

    expect(client.post).toHaveBeenCalledWith('/v2/cblSources/42:previewReadingGraph', request)
    // The v2 response maps to the existing UI type unchanged: every field the
    // page reads reaches the caller exactly as the server served it.
    expect(result).toBe(served)
    expect(result.source_list_id).toBe(42)
    expect(result.overlaps[0].choices[0].rollable_issue_ids).toEqual([103])
    expect(result.issues[0].issue_id).toBe(103)
  })
})
