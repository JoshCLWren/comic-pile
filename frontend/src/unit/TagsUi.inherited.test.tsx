import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { TagEditor } from '../components/Tags/TagEditor'
import { tagsApi } from '../services/api-tags'
import type { EffectiveTagsResponse, Tag } from '../services/api-tags'

vi.mock('../services/api-tags', async (importOriginal) => {
  // SAFETY: the palette constants and payload types are real; only the transport singleton is doubled
  const actual = await importOriginal<typeof import('../services/api-tags')>()
  return {
    ...actual,
    tagsApi: {
      list: vi.fn(),
      get: vi.fn(),
      create: vi.fn(),
      update: vi.fn(),
      delete: vi.fn(),
      usage: vi.fn(),
      assign: vi.fn(),
      unassign: vi.fn(),
      bulkAssign: vi.fn(),
      bulkUnassign: vi.fn(),
      effectiveForIssue: vi.fn(),
      effectiveForThread: vi.fn(),
      effectiveForPlan: vi.fn(),
    },
  }
})

vi.mock('../components/Tags/useAdminFlag', () => ({
  useAdminFlag: vi.fn(() => false),
}))

const mockedTagsApi = vi.mocked(tagsApi)

function makeTag(id: number, scope: 'global' | 'private' = 'private'): Tag {
  return {
    id,
    name: scope === 'global' ? `Global ${id}` : `Private ${id}`,
    normalized_name: `tag ${id}`,
    scope,
    owner_user_id: 1,
    color: '#DC2626',
    created_at: '',
    updated_at: '',
  }
}

function emptyEffective(): EffectiveTagsResponse {
  return { target_type: 'Issue', target_id: 11, direct_tags: [], effective_tags: [] }
}

function mustReadTag(): Tag {
  return {
    id: 5,
    name: 'Must Read',
    normalized_name: 'must read',
    scope: 'global',
    owner_user_id: null,
    color: '#DC2626',
    created_at: '',
    updated_at: '',
  }
}

/**
 * "Must Read" reaches issue #11 only through its thread The Ultimates
 * (issue #3426), so the picker must never offer a plain add for it.
 */
function inheritedEffective(): EffectiveTagsResponse {
  const tag = mustReadTag()
  return {
    target_type: 'Issue',
    target_id: 11,
    direct_tags: [],
    effective_tags: [
      {
        tag,
        direct: false,
        sources: [
          { target_type: 'Thread', target_id: 5, display_name: 'The Ultimates' },
        ],
      },
    ],
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockedTagsApi.effectiveForIssue.mockResolvedValue(emptyEffective())
  mockedTagsApi.list.mockResolvedValue({ tags: [] })
})

describe('TagEditor inherited tags (issue #3426)', () => {
  function renderEditor(props: Partial<React.ComponentProps<typeof TagEditor>> = {}) {
    return render(
      <MemoryRouter>
        <TagEditor
          targetType="Issue"
          targetId={11}
          targetLabel="#11"
          isOpen
          onClose={vi.fn()}
          {...props}
        />
      </MemoryRouter>,
    )
  }

  it('annotates a tag the issue already inherits instead of offering Add', async () => {
    const user = userEvent.setup()
    mockedTagsApi.effectiveForIssue.mockResolvedValue(inheritedEffective())
    mockedTagsApi.list.mockResolvedValue({ tags: [mustReadTag()] })

    renderEditor()

    // The inherited source is a global tag, which the picker hides until the
    // viewer searches (issue #6633).
    await user.type(screen.getByLabelText('Search tags'), 'must')
    // The picker marker carries the inheritance source; the chip list in the
    // same modal also renders its own "Inherited" marker, so the picker state
    // is keyed by that title.
    const marker = await screen.findByTitle('Inherited from The Ultimates')
    expect(marker).toHaveTextContent('Inherited')
    expect(screen.queryByRole('button', { name: 'Add' })).toBeNull()
    expect(mockedTagsApi.assign).not.toHaveBeenCalled()
  })

  it('still offers Add for a tag the issue neither holds directly nor inherits', async () => {
    mockedTagsApi.effectiveForIssue.mockResolvedValue(inheritedEffective())
    mockedTagsApi.list.mockResolvedValue({ tags: [makeTag(1)] })

    renderEditor()

    expect(await screen.findByRole('button', { name: 'Add' })).toBeInTheDocument()
    expect(screen.queryByTitle('Inherited from The Ultimates')).toBeNull()
    expect(screen.queryByText('Added')).toBeNull()
  })

  it('explains an inherited duplicate in the reuse box instead of offering another add', async () => {
    const user = userEvent.setup()
    mockedTagsApi.effectiveForIssue.mockResolvedValue(inheritedEffective())
    mockedTagsApi.list.mockResolvedValue({ tags: [mustReadTag()] })

    renderEditor()
    await user.type(screen.getByLabelText('New tag name'), 'Must Read')

    const box = await screen.findByRole('alert')
    expect(box).toHaveTextContent('already tags this issue via The Ultimates')
    expect(within(box).queryByRole('button')).toBeNull()
    expect(mockedTagsApi.assign).not.toHaveBeenCalled()
    expect(mockedTagsApi.create).not.toHaveBeenCalled()
  })

  it('refuses to double-tag when creation matches a global tag that is inherited', async () => {
    const user = userEvent.setup()
    mockedTagsApi.effectiveForIssue.mockResolvedValue(inheritedEffective())
    mockedTagsApi.list.mockResolvedValue({ tags: [makeTag(1)] })
    mockedTagsApi.create.mockResolvedValue({
      tag: mustReadTag(),
      redirected_to_global: true,
      near_matches: [],
    })

    renderEditor()
    await user.type(screen.getByLabelText('New tag name'), 'Must Read')
    await user.click(await screen.findByRole('button', { name: 'Create and add' }))

    expect(await screen.findByRole('status')).toHaveTextContent(
      'already tags this issue via The Ultimates',
    )
    expect(mockedTagsApi.assign).not.toHaveBeenCalled()
  })

  it('refuses to double-tag when reusing a global near-match that is inherited', async () => {
    const user = userEvent.setup()
    mockedTagsApi.effectiveForIssue.mockResolvedValue(inheritedEffective())
    mockedTagsApi.list.mockResolvedValue({ tags: [makeTag(1)] })
    mockedTagsApi.create.mockResolvedValue({
      tag: makeTag(10),
      redirected_to_global: false,
      near_matches: [
        {
          id: 5,
          name: 'Must Read',
          color: '#DC2626',
          normalized_name: 'must read',
          scope: 'global',
        },
      ],
    })

    renderEditor()
    await user.type(screen.getByLabelText('New tag name'), 'Must Read')
    await user.click(await screen.findByRole('button', { name: 'Create and add' }))
    await user.click(await screen.findByRole('button', { name: /Use global “Must Read”/i }))

    expect(await screen.findByRole('status')).toHaveTextContent(
      'already tags this issue via The Ultimates',
    )
    expect(mockedTagsApi.assign).not.toHaveBeenCalled()
  })

  it('opens the real source link from the inherited picker annotation (issue #4332)', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    mockedTagsApi.effectiveForIssue.mockResolvedValue(inheritedEffective())
    mockedTagsApi.list.mockResolvedValue({ tags: [mustReadTag()] })

    renderEditor({ onClose })

    // The inherited source is a global tag, which the picker hides until the
    // viewer searches (issue #6633).
    await user.type(screen.getByLabelText('Search tags'), 'must')
    // The picker used to render an inert "Inherited" label. It is now a
    // disclosure that exposes the same navigable sources as the chip.
    const marker = await screen.findByTitle('Inherited from The Ultimates')
    expect(marker).toHaveTextContent('Inherited')
    await user.click(marker)

    const sources = screen.getByRole('list', { name: /sources for must read/i })
    const link = within(sources).getByRole('link', {
      name: /open thread: the ultimates/i,
    })
    expect(link).toHaveAttribute('href', '/thread/5?tagEditor=thread')

    // Following the source leaves the issue editor so the source editor can
    // take focus.
    await user.click(link)
    expect(onClose).toHaveBeenCalled()
  })

  it('does not advertise inheritance sources when none contribute here (issue #4332)', async () => {
    mockedTagsApi.effectiveForIssue.mockResolvedValue(emptyEffective())

    renderEditor()

    await screen.findByText('On this issue')
    expect(
      screen.queryByText(/Inherited tags are read-only here/i),
    ).toBeNull()
  })
})
