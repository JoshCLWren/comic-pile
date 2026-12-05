import { useCallback, useEffect, useMemo } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import type { CreatorListItem } from '../../services/api-creators'
import { parseCreatorKey } from '../../utils/creatorKey'

/** Maximum number of creators the current comparison contract supports. */
export const MAX_COMPARISON_SELECTION = 4

/**
 * Parse the durable `keys` query parameter into a validated creator-key set.
 * The URL stays the single source of truth so Back/forward and reload restore
 * the exact selection. Malformed keys are dropped and duplicates collapse.
 */
export function parseSelectionKeys(rawKeys: string | null): Set<string> {
  const keys = new Set<string>()
  if (!rawKeys) return keys
  for (const candidate of rawKeys.split(',')) {
    const key = candidate.trim()
    if (!key || parseCreatorKey(key) === null) continue
    keys.add(key)
  }
  return keys
}

/**
 * Owns URL-backed comparison selection for both the directory and the compare
 * page's return links. Keys that are valid but off the loaded page stay in the
 * URL without consuming one of the four visible comparison slots.
 */
export function useCreatorSelection(items: readonly CreatorListItem[]) {
  const navigate = useNavigate()
  const [searchParams, setSearchParams] = useSearchParams()

  const updateSelectionUrl = useCallback(
    (keys: Set<string>) => {
      setSearchParams(
        (previous) => {
          const next = new URLSearchParams(previous)
          if (keys.size > 0) {
            next.set('keys', Array.from(keys).join(','))
          } else {
            next.delete('keys')
          }
          return next
        },
        { replace: true },
      )
    },
    [setSearchParams],
  )

  const parsedSelectionKeys = useMemo(
    () => parseSelectionKeys(searchParams.get('keys')),
    [searchParams],
  )
  // Canonical, validated keys from the URL (including off-page selections).
  // Detail links carry this string so returning from a creator page restores
  // the exact URL-backed comparison selection instead of dropping it.
  const selectionParam = useMemo(
    () => Array.from(parsedSelectionKeys).join(','),
    [parsedSelectionKeys],
  )

  const selectedKeys = useMemo(() => {
    const visible = new Set(items.map((item) => item.canonical_creator_key))
    const filtered = new Set<string>()
    for (const key of parsedSelectionKeys) {
      if (visible.has(key) && filtered.size < MAX_COMPARISON_SELECTION) {
        filtered.add(key)
      }
    }
    return filtered
  }, [parsedSelectionKeys, items])

  useEffect(() => {
    const rawKeys = searchParams.get('keys')
    if (!rawKeys) return
    const valid = parseSelectionKeys(rawKeys)
    const canonical = Array.from(valid).join(',')
    if (rawKeys !== canonical) {
      updateSelectionUrl(valid)
    }
  }, [searchParams, updateSelectionUrl])

  const selectionCount = selectedKeys.size
  const canCompare = selectionCount >= 2

  const toggle = useCallback(
    (key: string) => {
      const next = new Set(parsedSelectionKeys)
      if (next.has(key)) {
        next.delete(key)
      } else if (selectedKeys.size < MAX_COMPARISON_SELECTION) {
        next.add(key)
      } else {
        return
      }
      updateSelectionUrl(next)
    },
    [parsedSelectionKeys, selectedKeys.size, updateSelectionUrl],
  )

  const compare = useCallback(() => {
    if (selectedKeys.size >= 2) {
      const keys = Array.from(selectedKeys).join(',')
      navigate(`/creators/compare?keys=${encodeURIComponent(keys)}`)
    }
  }, [navigate, selectedKeys])

  const clear = useCallback(() => updateSelectionUrl(new Set()), [updateSelectionUrl])

  return { selectedKeys, selectionParam, selectionCount, canCompare, toggle, compare, clear }
}
