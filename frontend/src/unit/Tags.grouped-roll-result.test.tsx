/**
 * Grouped tag display on the Roll result (#7540).
 *
 * The reported defect: the "Your next comic" card stacked every tag as
 * `character:Ben Urich ×` with one orange dot and a delete control even in
 * read mode. The approved four-state spec (#7496, State 3) asks for
 * Characters & teams grouped without the `character:` prefix and no ×
 * outside Edit. These cases pin the display-only grouping: stored tag names
 * never change, and the flat list used by other surfaces keeps its behavior.
 */
import { cleanup, render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { AuthProvider } from '../App'
import { TagChips } from '../components/Tags/TagChips'
import { TagSection } from '../components/Tags/TagSection'
import { describeTagName, splitTagName } from '../components/Tags/tagGrouping'
import { clearAccessToken, setAccessToken } from '../services/api'
import type { EffectiveTagsResponse, Tag } from '../services/api-tags'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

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

/** One directly assigned tag per name, in the order given. */
function tagData(names: string[]): EffectiveTagsResponse {
  const tags = names.map((name, index) => makeTag(index + 1, name))
  return {
    target_type: 'Issue',
    target_id: 11,
    direct_tags: tags,
    effective_tags: tags.map((tag) => ({
      tag,
      direct: true,
      sources: [{ target_type: 'Issue', target_id: 11, display_name: '#11' }],
    })),
  }
}

describe('tag name grouping (#7540)', () => {
  it('splits only the first namespace so multi-colon names keep their label', () => {
    expect(splitTagName('character:Spider-Man: 2099')).toEqual({
      namespace: 'character',
      label: 'Spider-Man: 2099',
    })
    expect(splitTagName('Horror')).toEqual({ namespace: null, label: 'Horror' })
  })

  it('strips character and team prefixes under their own headings', () => {
    expect(describeTagName('character:Ben Urich')).toEqual({
      groupKey: 'characters',
      heading: 'Characters',
      displayName: 'Ben Urich',
    })
    expect(describeTagName('team:Defenders')).toEqual({
      groupKey: 'teams',
      heading: 'Teams',
      displayName: 'Defenders',
    })
  })

  it('matches namespaces case-insensitively and accepts plural spellings', () => {
    expect(describeTagName('Character:Ben Urich').groupKey).toBe('characters')
    expect(describeTagName('characters:Ben Urich').displayName).toBe('Ben Urich')
    expect(describeTagName('Teams:Defenders').groupKey).toBe('teams')
  })

  it('keeps unknown namespaces intact under the catch-all heading', () => {
    expect(describeTagName('physical:floppy')).toEqual({
      groupKey: 'other',
      heading: 'Other tags',
      displayName: 'physical:floppy',
    })
    expect(describeTagName('Horror')).toEqual({
      groupKey: 'other',
      heading: 'Other tags',
      displayName: 'Horror',
    })
  })
})

describe('grouped tag chips (#7540)', () => {
  it('renders Characters and Teams headings with prefix-free names', () => {
    render(
      <MemoryRouter>
        <TagChips
          data={tagData(['character:Ben Urich', 'team:Defenders', 'Horror'])}
          groupTags
        />
      </MemoryRouter>,
    )

    expect(screen.getByRole('heading', { name: 'Characters' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Teams' })).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Other tags' })).toBeInTheDocument()
    expect(screen.getByText('Ben Urich')).toBeInTheDocument()
    expect(screen.getByText('Defenders')).toBeInTheDocument()
    expect(screen.getByText('Horror')).toBeInTheDocument()
    expect(screen.queryByText('character:Ben Urich')).toBeNull()
    expect(
      within(screen.getByRole('list', { name: 'Characters' })).getByText('Ben Urich'),
    ).toBeInTheDocument()
  })

  it('collapses a group after six chips and expands it with +N more', async () => {
    const user = userEvent.setup()
    render(
      <MemoryRouter>
        <TagChips
          data={tagData(Array.from({ length: 8 }, (_, index) => `character:Hero ${index + 1}`))}
          groupTags
        />
      </MemoryRouter>,
    )

    expect(screen.getByText('Hero 6')).toBeInTheDocument()
    expect(screen.queryByText('Hero 7')).toBeNull()
    const more = screen.getByRole('button', { name: '+2 more' })
    expect(more).toHaveAttribute('aria-expanded', 'false')
    expect(more).toHaveAttribute('aria-controls', screen.getByRole('list', { name: 'Characters' }).id)

    await user.click(more)

    expect(screen.getByText('Hero 7')).toBeInTheDocument()
    expect(screen.getByText('Hero 8')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Show fewer' })).toHaveAttribute(
      'aria-expanded',
      'true',
    )
  })

  it('leaves the flat, ungrouped list with stored names unchanged', () => {
    render(
      <MemoryRouter>
        <TagChips data={tagData(['character:Ben Urich'])} />
      </MemoryRouter>,
    )

    expect(screen.getByText('character:Ben Urich')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Characters' })).toBeNull()
  })
})

describe('roll result tag removal mode (#7540)', () => {
  let transport: ReadingListTransport

  beforeEach(() => {
    setAccessToken('test-token')
    const data = tagData(['character:Ben Urich'])
    const handlers: HandlerMap = {
      'GET /api/v2/tags/effective/issues/11': () => ({ data }),
      'GET /api/v2/tags': () => ({ data: { tags: [] } }),
      'GET /api/v2/auth/me': () => ({
        data: { username: 'reader', email: 'reader@example.com', is_admin: false },
      }),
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

  it('hides × on the read chips and offers it inside Edit tags mode', async () => {
    const user = userEvent.setup()
    render(
      <MemoryRouter>
        <AuthProvider>
          <TagSection
            targetType="Issue"
            targetId={11}
            targetLabel="#11"
            grouped
            removal="editor"
          />
        </AuthProvider>
      </MemoryRouter>,
    )

    expect(await screen.findByText('Ben Urich')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /^Remove tag/ })).toBeNull()

    await user.click(screen.getByRole('button', { name: 'Edit tags' }))

    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByRole('button', { name: 'Remove tag character:Ben Urich' }))
      .toBeInTheDocument()
  })
})
