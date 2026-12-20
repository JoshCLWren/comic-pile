import { beforeEach, describe, expect, expectTypeOf, it } from 'vitest'

import {
  createReadingGraphApi,
  createReadingGraphProblemApi,
  type ReadingGraphPreview,
  type ReadingGraphPreviewRequest,
  type ReadingGraphRepairRequest,
  type ReadingGraphRepairResponse,
  type ReadingGraphResponse,
} from '../services/api-reading-graph'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const readingGraphApi = createReadingGraphApi(client)
const readingGraphProblemApi = createReadingGraphProblemApi(client)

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
    // The service validates and narrows the contract response at its boundary,
    // so the caller receives an equivalent domain object, not the served
    // reference: every field the page reads still matches what the server sent.
    expect(result).toEqual(served)
    expect(result.source_list_id).toBe(42)
    expect(result.overlaps[0].choices[0].rollable_issue_ids).toEqual([103])
    expect(result.issues[0].issue_id).toBe(103)
  })
})

describe('readingGraphProblemApi handler-derived operations', () => {
  beforeEach(() => {
    client.get.mockReset()
    client.post.mockReset()
  })

  it('reads and repairs the owned reading graph through typed operations', async () => {
    const graph: ReadingGraphResponse = {
      status: 'ok',
      cycles: [],
      cyclic_issue_ids: [],
      affected_lists: [],
      affected_threads: [],
      repairs: [],
      unresolved_reference_count: 0,
      frontier_audit: null,
    }
    const request: ReadingGraphRepairRequest = {
      action: 'delete_list',
      list_id: 7,
      issue_id: null,
      prerequisite_id: null,
      confirm: false,
    }
    const repaired: ReadingGraphRepairResponse = {
      applied: false,
      status_before: 'cycle',
      status_after: 'cycle',
      removed: 'Delete Reading List “Julix”',
      graph,
    }
    client.get.mockResolvedValueOnce(graph)
    client.post.mockResolvedValueOnce(repaired)

    await expect(readingGraphProblemApi.getGraph()).resolves.toBe(graph)
    await expect(readingGraphProblemApi.repair(request)).resolves.toBe(repaired)

    expect(client.get).toHaveBeenCalledWith('/v2/reading-graph', {})
    expect(client.post).toHaveBeenCalledWith('/v2/reading-graph/repairs', request)
    expectTypeOf(readingGraphProblemApi.getGraph).returns.toEqualTypeOf<Promise<ReadingGraphResponse>>()
    expectTypeOf(readingGraphProblemApi.repair).returns.toEqualTypeOf<Promise<ReadingGraphRepairResponse>>()
  })
})
