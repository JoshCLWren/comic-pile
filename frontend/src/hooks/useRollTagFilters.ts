import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { applySavedRollTagFilters } from '../query/tagCacheEffects'
import { queryKeys } from '../query/queryKeys'
import {
  rollTagFiltersApi,
  type RollTagFiltersResponse,
  type RollTagFiltersUpdate,
  type RollTagIncludeMode,
} from '../services/api-roll'

/** Editable Roll tag filters; exclusion wins over inclusion when both match. */
export interface RollTagFilterDraft {
  includeTagIds: number[]
  excludeTagIds: number[]
  includeMode: RollTagIncludeMode
}

export const EMPTY_ROLL_TAG_FILTER_DRAFT: RollTagFilterDraft = {
  includeTagIds: [],
  excludeTagIds: [],
  includeMode: 'any',
}

/** The contract's include mode is a string; anything but `all` means `any`. */
export function parseRollTagIncludeMode(value: string): RollTagIncludeMode {
  return value === 'all' ? 'all' : 'any'
}

/** The editable draft that reproduces the saved filters exactly. */
export function draftFromSavedFilters(saved: RollTagFiltersResponse | null): RollTagFilterDraft {
  if (!saved) return EMPTY_ROLL_TAG_FILTER_DRAFT
  return {
    includeTagIds: saved.include_tags.map((tag) => tag.id),
    excludeTagIds: saved.exclude_tags.map((tag) => tag.id),
    includeMode: parseRollTagIncludeMode(saved.include_mode),
  }
}

function sameIds(left: readonly number[], right: readonly number[]): boolean {
  const sortedRight = [...right].sort((a, b) => a - b)
  return (
    left.length === right.length &&
    [...left].sort((a, b) => a - b).every((id, index) => id === sortedRight[index])
  )
}

/** True when saving `draft` would not change the saved filters. */
export function draftMatchesSaved(
  draft: RollTagFilterDraft,
  saved: RollTagFiltersResponse | null,
): boolean {
  const current = draftFromSavedFilters(saved)
  return (
    sameIds(draft.includeTagIds, current.includeTagIds) &&
    sameIds(draft.excludeTagIds, current.excludeTagIds) &&
    (draft.includeTagIds.length === 0 || draft.includeMode === current.includeMode)
  )
}

function toUpdate(draft: RollTagFilterDraft): RollTagFiltersUpdate {
  return {
    include_tag_ids: draft.includeTagIds,
    exclude_tag_ids: draft.excludeTagIds,
    include_mode: draft.includeMode,
  }
}

/**
 * Saved Roll tag filters plus the one write path that replaces them (#6512).
 *
 * Reads only the scoped `GET /v2/roll/tagFilters` resource, never Bootstrap.
 * A successful save or clear updates the cached filters from the response
 * and refetches die-state and eligible issue ids once each.
 */
export function useRollTagFilters() {
  const queryClient = useQueryClient()
  const saved = useQuery({
    queryKey: queryKeys.roll.tagFilters(),
    queryFn: () => rollTagFiltersApi.get(),
  })
  const mutation = useMutation({
    mutationFn: (draft: RollTagFilterDraft) => rollTagFiltersApi.save(toUpdate(draft)),
    onSuccess: (response) => applySavedRollTagFilters(queryClient, response),
  })

  return {
    saved: saved.data ?? null,
    isLoading: saved.isLoading,
    loadError: saved.error,
    save: mutation.mutateAsync,
    clear: () => mutation.mutateAsync(EMPTY_ROLL_TAG_FILTER_DRAFT),
    isSaving: mutation.isPending,
    saveError: mutation.error,
  }
}
