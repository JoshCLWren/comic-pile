/**
 * Tag chips as an entry point into tag metadata (#7753).
 *
 * The Roll tag section is display-only today, so a reader can see a tag but
 * cannot learn what else carries it. These cases pin that a chip activates the
 * details view only when the hosting surface offers one, and that the Roll
 * section wires the dialog end to end.
 */
import { cleanup, render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { TagChips } from '../components/Tags/TagChips'
import { TagSection } from '../components/Tags/TagSection'
import { clearAccessToken, setAccessToken } from '../services/api'
import type { EffectiveTagsResponse, Tag, TagInsights } from '../services/api-tags'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import {
  installReadingListTransport,
  type ReadingListTransport,
} from './testUtils/readingListTransport'

function makeTag(id: number, name: string): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    scope: 'private',
    owner_user_id: 1,
    color: '#DC2626',
    created_at: '',
    updated_at: '',
  }
}

const directTag = makeTag(1, 'character:Ben Urich')
const inheritedTag = makeTag(2, 'team:Defenders')

function tagData(): EffectiveTagsResponse {
  return {
    target_type: 'Issue',
    target_id: 11,
    direct_tags: [directTag],
    effective_tags: [
      {
        tag: directTag,
        direct: true,
        sources: [{ target_type: 'Issue', target_id: 11, display_name: '#11' }],
      },
      {
        tag: inheritedTag,
        direct: false,
        sources: [{ target_type: 'Thread', target_id: 3, display_name: 'Defenders' }],
      },
    ],
  }
}

function insights(tag: Tag): TagInsights {
  return {
    tag,
    assignments_by_target_type: { Issue: 1 },
    total_assignments: 1,
    comic_count: 1,
    read_comics: 1,
    unread_comics: 0,
    ratings: {
      rated_comics: 1,
      average: 4.5,
      median: 4.5,
      minimum: 4.5,
      maximum: 4.5,
    },
    comics: [
      {
        issue_id: 11,
        thread_id: 3,
        thread_title: 'Cable',
        issue_number: '11',
        status: 'read',
        read_at: '2026-12-01T00:00:00.000Z',
        rating: 4.5,
        sources: ['Issue'],
      },
    ],
    limit: 50,
    next_cursor: null,
    has_more: false,
  }
}

describe('tag chip activation (#7753)', () => {
  it('reports direct and inherited chips through one callback', async () => {
    const user = userEvent.setup()
    const onTagClick = vi.fn()
    render(
      <MemoryRouter>
        <TagChips data={tagData()} groupTags onTagClick={onTagClick} />
      </MemoryRouter>,
    )

    await user.click(screen.getByRole('button', { name: 'View details for tag Ben Urich' }))
    expect(onTagClick).toHaveBeenLastCalledWith(directTag)

    await user.click(screen.getByRole('button', { name: 'View details for tag Defenders' }))
    expect(onTagClick).toHaveBeenLastCalledWith(inheritedTag)
  })

  it('stays display-only when the surface offers no details view', () => {
    render(
      <MemoryRouter>
        <TagChips data={tagData()} />
      </MemoryRouter>,
    )

    expect(screen.queryByRole('button', { name: /View details for tag/ })).toBeNull()
  })
})

describe('roll tag section opens tag metadata (#7753)', () => {
  let transport: ReadingListTransport

  beforeEach(() => {
    setAccessToken('test-token')
    const data = tagData()
    const handlers: HandlerMap = {
      'GET /api/v2/tags/effective/issues/11': () => ({ data }),
      'GET /api/v2/tags/1/insights': () => ({ data: insights(directTag) }),
    }
    transport = installReadingListTransport(handlers)
  })

  afterEach(() => {
    const unhandled = transport.ledger.unhandled()
    cleanup()
    transport.restore()
    clearAccessToken()
    vi.restoreAllMocks()
    expect(unhandled).toEqual([])
  })

  it('opens the tag details dialog from a chip', async () => {
    const user = userEvent.setup()
    render(
      <MemoryRouter>
        <TagSection
          targetType="Issue"
          targetId={11}
          targetLabel="#11"
          grouped
          removal="editor"
          tagInsights
        />
      </MemoryRouter>,
    )

    await user.click(
      await screen.findByRole('button', { name: 'View details for tag Ben Urich' }),
    )

    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('Tag · character:Ben Urich')).toBeInTheDocument()
    expect(await within(dialog).findByText('Average rating')).toBeInTheDocument()
    expect(within(dialog).getAllByText('4.50').length).toBeGreaterThan(0)
    expect(within(dialog).getByText('Cable #11')).toBeInTheDocument()
  })
})
