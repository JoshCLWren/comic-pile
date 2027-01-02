import { renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useDeepLinkArrival } from '../pages/ThreadDetailView/useThreadArrival'
import { beginRouteRestore } from '../scroll/scrollCoordinator'
import type { useThreadIssuePages } from '../hooks/useThreadIssues'

// SAFETY: arrival on a rendered row reads none of the paging state.
const issuesQuery = {} as ReturnType<typeof useThreadIssuePages>

describe('deep-link arrival during a route restore (#3626)', () => {
  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('scrolls to the issue only after the restore has ended', () => {
    const row = document.createElement('div')
    row.id = 'issue-7'
    row.tabIndex = -1
    const scrollIntoView = vi.fn()
    row.scrollIntoView = scrollIntoView
    document.body.append(row)
    const endRestore = beginRouteRestore()

    renderHook(() => useDeepLinkArrival({
      threadTagEditorRequested: false,
      issuesExpanded: true,
      requestedIssueId: 7,
      hasIssueParam: true,
      locationKey: 'arrival',
      issuesQuery,
      focusedIssueRef: { current: null },
      setDeepLinkedIssueId: vi.fn(),
      setDeepLinkNotice: vi.fn(),
    }))

    // A scroll now would be undone when the restore puts the page at the top.
    expect(scrollIntoView).not.toHaveBeenCalled()
    expect(document.activeElement).toBe(row)

    endRestore()
    expect(scrollIntoView).toHaveBeenCalledWith({ block: 'center', behavior: 'instant' })
  })
})
