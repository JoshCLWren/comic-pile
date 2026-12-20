import { render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { TagEditor } from '../components/Tags/TagEditor'
import api from '../services/api'
import type { CreateTagResponse, EffectiveTagsResponse, Tag, TagListResponse } from '../services/api-tags'
import {
  installNetworkLedger,
  type HandlerMap,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const TAGS = '/api/v2/tags'
const EFFECTIVE = `GET ${TAGS}/effective/issues/11`
const originalAdapter = api.defaults.adapter

let served: HandlerMap
let ledger: NetworkLedger

function serveEffective(data: EffectiveTagsResponse) {
  served[EFFECTIVE] = () => ({ data })
}

function serveList(data: TagListResponse) {
  served[`GET ${TAGS}`] = () => ({ data })
}

function serveCreate(data: CreateTagResponse) {
  served[`POST ${TAGS}`] = () => ({ data })
}

/** Tag writes the editor sent; the inherited cases must never assign. */
function tagWrites(): string[] {
  return ledger.requests()
    .filter((request) => request.method !== 'GET' && request.path.startsWith(TAGS))
    .map((request) => `${request.method} ${request.path}`)
}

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
  served = {}
  ledger = installNetworkLedger(api, { handlers: served })
  serveEffective(emptyEffective())
  serveList({ tags: [] })
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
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
    serveEffective(inheritedEffective())
    serveList({ tags: [mustReadTag()] })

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
    expect(tagWrites()).toEqual([])
  })

  it('still offers Add for a tag the issue neither holds directly nor inherits', async () => {
    serveEffective(inheritedEffective())
    serveList({ tags: [makeTag(1)] })

    renderEditor()

    expect(await screen.findByRole('button', { name: 'Add' })).toBeInTheDocument()
    expect(screen.queryByTitle('Inherited from The Ultimates')).toBeNull()
    expect(screen.queryByText('Added')).toBeNull()
  })

  it('explains an inherited duplicate in the reuse box instead of offering another add', async () => {
    const user = userEvent.setup()
    serveEffective(inheritedEffective())
    serveList({ tags: [mustReadTag()] })

    renderEditor()
    await user.type(screen.getByLabelText('New tag name'), 'Must Read')

    const box = await screen.findByRole('alert')
    expect(box).toHaveTextContent('already tags this issue via The Ultimates')
    expect(within(box).queryByRole('button')).toBeNull()
    expect(tagWrites()).toEqual([])
  })

  it('refuses to double-tag when creation matches a global tag that is inherited', async () => {
    const user = userEvent.setup()
    serveEffective(inheritedEffective())
    serveList({ tags: [makeTag(1)] })
    serveCreate({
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
    expect(tagWrites()).toEqual([`POST ${TAGS}`])
  })

  it('refuses to double-tag when reusing a global near-match that is inherited', async () => {
    const user = userEvent.setup()
    serveEffective(inheritedEffective())
    serveList({ tags: [makeTag(1)] })
    serveCreate({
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
    expect(tagWrites()).toEqual([`POST ${TAGS}`])
  })

  it('opens the real source link from the inherited picker annotation (issue #4332)', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    serveEffective(inheritedEffective())
    serveList({ tags: [mustReadTag()] })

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
    serveEffective(emptyEffective())

    renderEditor()

    await screen.findByText('On this issue')
    expect(
      screen.queryByText(/Inherited tags are read-only here/i),
    ).toBeNull()
  })
})
