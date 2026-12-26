import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

/**
 * Tag wire types, taken from the OpenAPI operations registered on the Rust tag
 * handlers (#6764). A tag is global (visible to everyone) or private
 * (owner-only); `TagScope` and `TagTargetType` are the server's closed sets.
 */
type Schemas = components['schemas']

export type Tag = Schemas['Tag']
export type TagListResponse = Schemas['TagListResponse']
export type NearMatch = Schemas['NearMatch']
export type TagScope = Schemas['TagScope']
export type CreateTagPayload = Schemas['CreateTagRequest']
export type CreateTagResponse = Schemas['CreateTagResponse']
export type UpdateTagPayload = Schemas['UpdateTagRequest']
export type TagTargetType = Schemas['TagTargetType']
export type AssignTagPayload = Schemas['AssignTagRequest']
export type TagAssignment = Schemas['TagAssignmentResponse']
export type BulkAssignPayload = Schemas['BulkAssignRequest']
export type BulkAssignResponse = Schemas['BulkAssignResponse']
export type TagUsage = Schemas['TagUsageResponse']
export type TagInsights = Schemas['TagInsightsResponse']
export type TagInsightsComic = Schemas['TagInsightsComic']
export type TagRatingStats = Schemas['TagRatingStats']
export type DeleteTagResponse = Schemas['TagDeleteResponse']
export type InheritanceSource = Schemas['InheritanceSource']
export type EffectiveTag = Schemas['EffectiveTag']
export type EffectiveTagsResponse = Schemas['EffectiveTagsResponse']
export type ThreadIssuesEffectiveTagsResponse = Schemas['ThreadIssuesEffectiveTagsResponse']

export const TAG_COLOR_NAMES = [
  'red',
  'orange',
  'amber',
  'yellow',
  'lime',
  'green',
  'emerald',
  'teal',
  'cyan',
  'sky',
  'blue',
  'indigo',
  'violet',
  'purple',
  'fuchsia',
  'pink',
  'rose',
  'crimson',
  'burgundy',
  'maroon',
  'brown',
  'gold',
  'bronze',
  'khaki',
  'olive',
  'forest',
  'mint',
  'ice',
  'cobalt',
  'royal',
  'violet-deep',
  'magenta',
] as const

export type TagColorName = (typeof TAG_COLOR_NAMES)[number]

export const DEFAULT_TAG_COLOR_NAME: TagColorName = 'red'

/**
 * Fixed 32-color palette hex values, mirroring `app/constants.py`.
 * The API stores and returns hex, so the picker and dots resolve names here.
 */
export const TAG_COLOR_HEX: Record<TagColorName, string> = {
  red: '#DC2626',
  orange: '#F97316',
  amber: '#F59E0B',
  yellow: '#EAB308',
  lime: '#84CC16',
  green: '#22C55E',
  emerald: '#10B981',
  teal: '#14B8A6',
  cyan: '#06B6D4',
  sky: '#0EA5E9',
  blue: '#3B82F6',
  indigo: '#6366F1',
  violet: '#8B5CF6',
  purple: '#A855F7',
  fuchsia: '#D946EF',
  pink: '#EC4899',
  rose: '#F43F5E',
  crimson: '#B91C1C',
  burgundy: '#7F1D1D',
  maroon: '#78350F',
  brown: '#92400E',
  gold: '#D97706',
  bronze: '#B45309',
  khaki: '#A16207',
  olive: '#65A30D',
  forest: '#15803D',
  mint: '#34D399',
  ice: '#22D3EE',
  cobalt: '#2563EB',
  royal: '#4F46E5',
  'violet-deep': '#7C3AED',
  magenta: '#E879F9',
}

/** Resolve a palette hex (any casing) to its color name, if it is in the palette. */
export function tagColorName(hex: string): TagColorName | null {
  const normalized = hex.trim().toLowerCase()
  for (const name of TAG_COLOR_NAMES) {
    if (TAG_COLOR_HEX[name].toLowerCase() === normalized || name === normalized) {
      return name
    }
  }
  return null
}

/**
 * Tag API service (issue #3032).
 * Provides CRUD, search, assignment, bulk assignment, usage preview for the
 * delete-confirmation dialog, and effective-tag reads with inheritance sources.
 */
export function createTagsApi(client: HttpClient) {
  const tag = (tagId: number) => ({ path: { tag_id: tagId } })
  return {
    /** List tags visible to the caller, optionally filtered by name. */
    list: async (search?: string): Promise<TagListResponse> => {
      const trimmed = search?.trim()
      return typedOperation(client, 'get', '/api/v2/tags', trimmed ? { query: { search: trimmed } } : {})
    },
    get: (id: number) => typedOperation(client, 'get', '/api/v2/tags/{tag_id}', tag(id)),
    create: (data: CreateTagPayload) => typedOperation(client, 'post', '/api/v2/tags', { body: data }),
    update: (id: number, data: UpdateTagPayload) =>
      typedOperation(client, 'patch', '/api/v2/tags/{tag_id}', { ...tag(id), body: data }),
    delete: (id: number) => typedOperation(client, 'delete', '/api/v2/tags/{tag_id}', tag(id)),
    usage: (id: number) => typedOperation(client, 'get', '/api/v2/tags/{tag_id}/usage', tag(id)),
    /** Reader-scoped metadata: tagged comics, direct assignment counts and ratings. */
    insights: (id: number, params: { limit?: number; offset?: number } = {}) =>
      typedOperation(client, 'get', '/api/v2/tags/{tag_id}/insights', {
        ...tag(id),
        query: params,
      }),
    assign: (id: number, data: AssignTagPayload) =>
      typedOperation(client, 'post', '/api/v2/tags/{tag_id}/assignments', { ...tag(id), body: data }),
    unassign: (id: number, data: AssignTagPayload) =>
      typedOperation(client, 'delete', '/api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}', {
        path: { tag_id: id, target_type: data.target_type, target_id: data.target_id },
      }),
    /** Attach one tag to many targets; unrelated tags are never touched. */
    bulkAssign: (id: number, data: BulkAssignPayload) =>
      typedOperation(client, 'post', '/api/v2/tags/{tag_id}/assignment-batches', { ...tag(id), body: data }),
    /** Detach one tag from many targets; unrelated tags are never touched. */
    bulkUnassign: (id: number, data: BulkAssignPayload) =>
      typedOperation(client, 'post', '/api/v2/tags/{tag_id}/unassignment-batches', { ...tag(id), body: data }),
    effectiveForIssue: (issueId: number) =>
      typedOperation(client, 'get', '/api/v2/tags/effective/issues/{issue_id}', { path: { issue_id: issueId } }),
    effectiveForThread: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/tags/effective/threads/{thread_id}', { path: { thread_id: threadId } }),
    /**
     * Bulk effective tags for every issue in one thread (issue #3422).
     * Powers the thread detail issue rows so the client never issues one
     * request per issue.
     */
    threadIssuesEffective: (threadId: number) =>
      typedOperation(client, 'get', '/api/v2/tags/effective/threads/{thread_id}/issues', {
        path: { thread_id: threadId },
      }),
  }
}

export const tagsApi = createTagsApi(defaultHttpClient())
