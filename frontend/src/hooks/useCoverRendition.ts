import { useState } from 'react'

/**
 * Walk a cover's renditions in order of preference. A URL that failed to load
 * is skipped, so a provider asset that lacks one size still shows at the next.
 */
export function useCoverRendition(...renditions: (string | null)[]) {
  const [failedUrls, setFailedUrls] = useState<readonly string[]>([])
  const candidates = renditions.filter((url): url is string => Boolean(url))
  const url = candidates.find((candidate) => !failedUrls.includes(candidate)) ?? null
  return {
    url,
    /** No other rendition remains once this one fails. */
    isLast: url === candidates[candidates.length - 1],
    markFailed: () => {
      if (url) setFailedUrls((failed) => [...failed, url])
    },
  }
}
