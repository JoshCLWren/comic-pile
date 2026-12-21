import { beforeEach, describe, expect, expectTypeOf, it } from 'vitest'

import {
  createCustomCBLApi,
  type AbandonmentOperation,
  type AbandonmentPreview,
  type CustomCBL,
  type ReadingListReader,
  type ReplacementCommitPayload,
  type ReplacementCommitResult,
  type ReplacementPreviewPayload,
  type ReplacementPreviewResult,
  type ReplacementUndoPayload,
  type ReplacementUndoResult,
} from '../services/api-custom-cbl'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const customCBLApi = createCustomCBLApi(client)

beforeEach(() => {
  client.get.mockReset()
  client.post.mockReset()
  client.put.mockReset()
  client.delete.mockReset()
})

describe('customCBLApi', () => {
  it('requests new-to-me shared definitions by default and includes mine on request', async () => {
    const page = { definitions: [], next_page_token: null }
    client.get.mockResolvedValue(page).mockResolvedValueOnce(page)

    await expect(customCBLApi.definitions(undefined, 'Omega')).resolves.toEqual(page)
    expect(client.get).toHaveBeenNthCalledWith(1, '/v2/globalCblDefinitions', {
      params: { page_size: 50, page_token: undefined, q: 'Omega' },
    })

    await expect(customCBLApi.definitions(undefined, 'Omega', true)).resolves.toEqual(page)
    expect(client.get).toHaveBeenNthCalledWith(2, '/v2/globalCblDefinitions', {
      params: { page_size: 50, page_token: undefined, q: 'Omega', include_mine: true },
    })
  })

  it('lists and loads custom CBLs', async () => {
    const lists = [{ id: 9, name: 'Starman into JSA', description: null, mode: 'loose', issue_count: 3, updated_at: '2026-09-14T03:00:00Z' }]
    const detail = { ...lists[0], user_id: 1, created_at: lists[0].updated_at, entries: [] }
    client.get.mockResolvedValueOnce(lists).mockResolvedValueOnce(detail)

    await expect(customCBLApi.list()).resolves.toEqual(lists)
    await expect(customCBLApi.get(9)).resolves.toEqual(detail)

    expect(client.get).toHaveBeenNthCalledWith(1, '/v2/reading-lists', {})
    expect(client.get).toHaveBeenNthCalledWith(2, '/v2/reading-lists/9', {})
  })

  it('creates, updates, and deletes an exact ordered list', async () => {
    const payload = {
      name: 'Starman into JSA',
      description: 'Bridge at #55',
      issue_ids: [26360, 30001, 30002],
    }
    const response = {
      id: 9,
      user_id: 1,
      name: payload.name,
      description: payload.description,
      mode: 'loose',
      issue_count: 3,
      created_at: '2026-09-14T03:00:00Z',
      updated_at: '2026-09-14T03:00:00Z',
      entries: [],
    }
    client.post.mockResolvedValueOnce(response)
    client.put.mockResolvedValueOnce(response)
    client.delete.mockResolvedValueOnce(undefined)

    await expect(customCBLApi.create(payload)).resolves.toEqual(response)
    await expect(customCBLApi.update(9, payload)).resolves.toEqual(response)
    await expect(customCBLApi.delete(9)).resolves.toBeUndefined()

    expect(client.post).toHaveBeenCalledWith('/v2/reading-lists', payload)
    expect(client.put).toHaveBeenCalledWith('/v2/reading-lists/9', payload)
    expect(client.delete).toHaveBeenCalledWith('/v2/reading-lists/9', { data: undefined })
  })

  it('searches canonical issues with the requested limit', async () => {
    const matches = [
      { issue_id: 26360, thread_id: 180, series_name: 'Starman', issue_number: '55', status: 'unread' },
    ]
    client.get.mockResolvedValueOnce(matches).mockResolvedValueOnce(matches)

    await expect(customCBLApi.searchIssues('Starman')).resolves.toEqual(matches)
    await expect(customCBLApi.searchIssues('Starman', 12)).resolves.toEqual(matches)

    expect(client.get).toHaveBeenNthCalledWith(1, '/v2/reading-lists/issue-candidates', {
      params: { q: 'Starman', limit: 30 },
    })
    expect(client.get).toHaveBeenNthCalledWith(2, '/v2/reading-lists/issue-candidates', {
      params: { q: 'Starman', limit: 12 },
    })
  })

  it('exports the list as text XML', async () => {
    const xml = '<ReadingList><Name>Starman into JSA</Name></ReadingList>'
    client.get.mockResolvedValueOnce(xml)

    await expect(customCBLApi.exportXml(9)).resolves.toBe(xml)

    expect(client.get).toHaveBeenCalledWith('/v2/reading-lists/9/export', {
      responseType: 'text',
    })
  })

  it('previews a replacement against the exact owned list ID', async () => {
    const payload: ReplacementPreviewPayload = {
      source_list_id: 42,
      series_decisions: { jsa: true },
      entry_decisions: { '7': false },
    }
    const result: ReplacementPreviewResult = {
      target_list_id: 9,
      target_list_name: 'Starman into JSA',
      source_list_id: 42,
      content_hash: 'hash-1',
      revision_sha: 'rev-1',
      expected_updated_at: '2026-09-14T03:00:00Z',
      before: [],
      after: [],
      omitted_manual_issue_ids: [30001],
      unresolved_count: 2,
      adoption_entries: {},
      overlap_decisions: {},
    }
    client.post.mockResolvedValueOnce(result)

    await expect(customCBLApi.replacementPreview(9, payload)).resolves.toEqual(result)
    expect(client.post).toHaveBeenCalledWith('/v2/reading-lists/9/replacements:preview', payload)
  })

  it('commits a guarded replacement with the full reviewed intent', async () => {
    const payload: ReplacementCommitPayload = {
      source_list_id: 42,
      content_hash: 'hash-1',
      revision_sha: 'rev-1',
      expected_updated_at: '2026-09-14T03:00:00Z',
      issue_ids: [26360, 30002],
      entry_intents: {
        '26360': {
          gate: 'hold',
          skipped: false,
          is_checkpoint: false,
          checkpoint_target_issue_ids: [],
        },
      },
      overlap_decisions: { jsa: true },
      series_decisions: { jsa: true },
      entry_decisions: { '7': false },
      confirm_manual_removals: true,
      idempotency_key: 'replace-attempt-1',
    }
    const result: ReplacementCommitResult = {
      target_list_id: 9,
      snapshot_id: 12,
      updated_at: '2026-09-14T03:05:00Z',
      applied_issue_ids: [26360, 30002],
      preserved_manual_issue_ids: [],
      replayed: false,
    }
    client.post.mockResolvedValueOnce(result)

    await expect(customCBLApi.replacementCommit(9, payload)).resolves.toEqual(result)
    expect(client.post).toHaveBeenCalledWith('/v2/reading-lists/9/replacements', payload)
  })

  it('maps the latest durable replacement snapshot to its Undo token', async () => {
    client.get.mockResolvedValueOnce({
      snapshot_id: 12,
      expected_updated_at: '2026-09-14T03:05:00Z',
      source_label: 'Alpha Flight',
    })

    await expect(customCBLApi.replacementUndoSnapshot(9)).resolves.toEqual({
      listId: 9,
      snapshotId: 12,
      expectedUpdatedAt: '2026-09-14T03:05:00Z',
      sourceLabel: 'Alpha Flight',
    })
    expect(client.get).toHaveBeenCalledWith('/v2/reading-lists/9/replacement-snapshots/latest', {})
  })

  it('maps an empty 200 snapshot answer to null without an error', async () => {
    client.get.mockResolvedValueOnce(null)

    await expect(customCBLApi.replacementUndoSnapshot(9)).resolves.toBeNull()
  })

  it('resolves a missing durable replacement snapshot to null', async () => {
    client.get.mockRejectedValueOnce({ response: { status: 404 } })

    await expect(customCBLApi.replacementUndoSnapshot(9)).resolves.toBeNull()
  })

  it('rethrows durable replacement snapshot failures other than 404', async () => {
    const failure = { response: { status: 503 } }
    client.get.mockRejectedValueOnce(failure)

    await expect(customCBLApi.replacementUndoSnapshot(9)).rejects.toBe(failure)
  })

  it('undoes a committed replacement with the snapshot version token', async () => {
    const payload: ReplacementUndoPayload = {
      expected_updated_at: '2026-09-14T03:05:00Z',
      snapshot_id: 12,
      idempotency_key: 'undo-attempt-1',
    }
    const result: ReplacementUndoResult = {
      target_list_id: 9,
      snapshot_id: 12,
      updated_at: '2026-09-14T03:10:00Z',
      restored_issue_ids: [26360, 30001],
      replayed: false,
    }
    client.post.mockResolvedValueOnce(result)

    await expect(customCBLApi.replacementUndo(9, payload)).resolves.toEqual(result)
    expect(client.post).toHaveBeenCalledWith('/v2/reading-lists/9/replacements:undo', payload)
  })

  it('reads the reader projection and shared definition through exact path operations', async () => {
    const reader = { list_id: 9, name: 'Starman into JSA', mode: 'loose', entries: [] }
    const shared = { definition: null }
    client.get.mockResolvedValueOnce(reader).mockResolvedValueOnce(shared)

    await expect(customCBLApi.getReader(9)).resolves.toEqual(reader)
    await expect(customCBLApi.sharedDefinitionForList(9)).resolves.toEqual(shared)

    expect(client.get).toHaveBeenNthCalledWith(1, '/v2/reading-lists/9/reader', {})
    expect(client.get).toHaveBeenNthCalledWith(2, '/v2/reading-lists/9/sharedDefinition', {})
  })

  it('checks thread memberships with and without an excluded list', async () => {
    const checked = { thread_ids: [4, 9] }
    client.post.mockResolvedValueOnce(checked).mockResolvedValueOnce(checked)

    await expect(customCBLApi.checkThreadMemberships([4, 9])).resolves.toEqual(checked)
    await expect(customCBLApi.checkThreadMemberships([4, 9], 7)).resolves.toEqual(checked)

    expect(client.post).toHaveBeenNthCalledWith(1, '/v2/reading-lists/memberships:check', {
      thread_ids: [4, 9],
    })
    expect(client.post).toHaveBeenNthCalledWith(2, '/v2/reading-lists/memberships:check', {
      thread_ids: [4, 9],
      exclude_list_id: 7,
    })
  })

  it('reads, saves, and removes overlap decisions with the version token', async () => {
    const overlaps = { list_id: 9, updated_at: 'v1', candidate_volumes: [], decisions: [] }
    const write = { continuing_volume_id: 'vol-a', waiting_volume_id: 'vol-b', expected_updated_at: 'v1' }
    client.get.mockResolvedValueOnce(overlaps)
    client.put.mockResolvedValueOnce(overlaps)
    client.delete.mockResolvedValueOnce(overlaps)

    await expect(customCBLApi.overlaps(9)).resolves.toEqual(overlaps)
    await expect(customCBLApi.saveOverlap(9, write)).resolves.toEqual(overlaps)
    await expect(customCBLApi.removeOverlap(9, 12, 'v1')).resolves.toEqual(overlaps)

    expect(client.get).toHaveBeenCalledWith('/v2/reading-lists/9/overlap-decisions', {})
    expect(client.put).toHaveBeenCalledWith('/v2/reading-lists/9/overlap-decisions', write)
    expect(client.delete).toHaveBeenCalledWith('/v2/reading-lists/9/overlap-decisions/12', {
      params: { expected_updated_at: 'v1' },
      data: undefined,
    })
  })

  it('previews, commits, lists, and restores abandonment operations', async () => {
    const request = { mode: 'whole_list', expected_scope_hash: 'scope-1' }
    const preview = {
      list_id: 9,
      list_name: 'Starman into JSA',
      mode: 'whole_list',
      anchor_issue_id: null,
      scope_hash: 'scope-1',
      affected_series_count: 0,
      unread_issue_count: 0,
      whole_series_count: 0,
      issue_scoped_count: 0,
      protected_series_count: 0,
      protected_issue_count: 0,
      reachable_issue_count: 0,
      reachable_issue_ids: [],
      affected_personal_lists: [],
      shared_commitments: [],
      series: [],
    }
    const operation = {
      id: 31,
      list_id: 9,
      mode: 'whole_list',
      anchor_issue_id: null,
      status: 'committed',
      scope_hash: 'scope-1',
      queue_exclusion_group_id: null,
      created_at: '2026-09-14T03:05:00Z',
      restored_at: null,
      idempotent: false,
      excluded_thread_ids: [],
      excluded_issue_ids: [],
      skipped_entry_ids: [],
    }
    const restored = { ...operation, status: 'restored', restored_at: '2026-09-14T03:10:00Z' }
    client.post.mockResolvedValueOnce(preview).mockResolvedValueOnce(operation)
    client.get.mockResolvedValueOnce({ operations: [operation] })
    client.delete.mockResolvedValueOnce(restored)

    await expect(customCBLApi.previewAbandonment(9, request)).resolves.toEqual(preview)
    await expect(customCBLApi.commitAbandonment(9, request)).resolves.toEqual(operation)
    await expect(customCBLApi.listAbandonments(9)).resolves.toEqual({ operations: [operation] })
    await expect(customCBLApi.restoreAbandonment(9, 31)).resolves.toEqual(restored)

    expect(client.post).toHaveBeenNthCalledWith(1, '/v2/reading-lists/9/abandonment-previews', request)
    expect(client.post).toHaveBeenNthCalledWith(2, '/v2/reading-lists/9/abandonments', request)
    expect(client.get).toHaveBeenCalledWith('/v2/reading-lists/9/abandonments', {})
    expect(client.delete).toHaveBeenCalledWith('/v2/reading-lists/9/abandonments/31', { data: undefined })
  })

  it('takes reading-list, reader, abandonment, XML, and replacement messages from the contract', () => {
    const compileOnly = () => {
      const list: Promise<CustomCBL> = customCBLApi.get(9)
      const lists: Promise<Array<{ id: number }>> = customCBLApi.list()
      const reader: Promise<ReadingListReader> = customCBLApi.getReader(9)
      const xml: Promise<string> = customCBLApi.exportXml(9)
      const preview: Promise<AbandonmentPreview> = customCBLApi.previewAbandonment(9, { mode: 'whole_list' })
      const operation: Promise<AbandonmentOperation | null> = customCBLApi.commitAbandonment(9, { mode: 'whole_list' })
      const replacement: Promise<ReplacementPreviewResult> = customCBLApi.replacementPreview(9, { source_list_id: 42 })
      return [list, lists, reader, xml, preview, operation, replacement]
    }
    expectTypeOf(compileOnly).returns.toBeArray()
  })
})
