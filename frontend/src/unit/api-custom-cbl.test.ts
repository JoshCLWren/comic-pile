import { beforeEach, describe, expect, it } from 'vitest'

import {
  createCustomCBLApi,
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
  it('lists and loads custom CBLs', async () => {
    const lists = [{ id: 9, name: 'Starman into JSA', description: null, issue_count: 3, updated_at: '2026-09-14T03:00:00Z' }]
    const detail = { ...lists[0], user_id: 1, created_at: lists[0].updated_at, entries: [] }
    client.get.mockResolvedValueOnce(lists).mockResolvedValueOnce(detail)

    await expect(customCBLApi.list()).resolves.toEqual(lists)
    await expect(customCBLApi.get(9)).resolves.toEqual(detail)

    expect(client.get).toHaveBeenNthCalledWith(1, '/v2/reading-lists')
    expect(client.get).toHaveBeenNthCalledWith(2, '/v2/reading-lists/9')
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
    expect(client.delete).toHaveBeenCalledWith('/v2/reading-lists/9')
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

  it('applies to a Reading Plan with or without an explicit lane', async () => {
    const result = {
      id: 18,
      user_id: 1,
      name: 'Starman + JSA',
      ordering_mode: 'strict_sequential' as const,
      lanes: [{ id: 'main', name: 'Main', order: 0 }],
      nodes: [],
      created_at: '2026-09-14T03:00:00Z',
      updated_at: '2026-09-14T03:05:00Z',
      added_issue_ids: [30001, 30002],
      skipped_existing_issue_ids: [26360],
    }
    client.post.mockResolvedValue(result)

    await expect(customCBLApi.apply(9, 18)).resolves.toEqual(result)
    await expect(customCBLApi.apply(9, 18, 'main')).resolves.toEqual(result)

    expect(client.post).toHaveBeenNthCalledWith(
      1,
      '/v2/reading-lists/9/reading-plans/18/applications',
      { lane_id: null },
    )
    expect(client.post).toHaveBeenNthCalledWith(
      2,
      '/v2/reading-lists/9/reading-plans/18/applications',
      { lane_id: 'main' },
    )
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
    expect(client.get).toHaveBeenCalledWith('/v2/reading-lists/9/replacement-snapshots/latest')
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
})
