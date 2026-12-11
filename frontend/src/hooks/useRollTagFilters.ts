import { useState, useCallback, useMemo } from 'react'

export interface TagFilter {
  include: number[]
  exclude: number[]
  mode: 'ANY' | 'ALL'
}

export function useRollTagFilters() {
  const [filters, setFilters] = useState<TagFilter>({
    include: [],
    exclude: [],
    mode: 'ANY',
  })

  const setInclude = useCallback((ids: number[]) => {
    setFilters((prev) => ({ ...prev, include: ids }))
  }, [])

  const setExclude = useCallback((ids: number[]) => {
    setFilters((prev) => ({ ...prev, exclude: ids }))
  }, [])

  const setMode = useCallback((mode: 'ANY' | 'ALL') => {
    setFilters((prev) => ({ ...prev, mode }))
  }, [])

  const clear = useCallback(() => {
    setFilters({ include: [], exclude: [], mode: 'ANY' })
  }, [])

  const reset = useCallback(() => {
    // Assuming reset might restore from server or just clear, following spec: clear/reset
    clear()
  }, [clear])

  return {
    filters,
    setInclude,
    setExclude,
    setMode,
    clear,
    reset,
  }
}
