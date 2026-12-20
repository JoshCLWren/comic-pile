import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import { ReadingListCoverStrip } from '../components/readingLists/ReadingListCoverStrip'
import type { IssueCard } from '../services/issueCardsApi'

function card(issueId: number, cover: string): IssueCard {
  return {
    issue_id: issueId,
    thread_id: 500 + issueId,
    thread_title: `Series ${issueId}`,
    issue_number: String(issueId),
    status: 'unread',
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    cover_image_url: cover,
  }
}

const uploads = (variant: string, file: string) =>
  `https://comicvine.gamespot.com/a/uploads/${variant}/1/1234/${file}`

describe('ReadingListCoverStrip cover resolution (#6722)', () => {
  it('requests the compact provider variant for every 44x66 thumbnail', () => {
    render(
      <ReadingListCoverStrip
        issueIds={[1, 2]}
        cardsByIssue={
          new Map([
            [1, card(1, uploads('original', 'issue-1.jpg'))],
            [2, card(2, uploads('scale_large', 'issue-2.jpg'))],
          ])
        }
        label="Covers in Julix"
      />,
    )

    expect(screen.getAllByRole('img')).toHaveLength(2)
    expect(screen.getByRole('img', { name: 'Cover for Series 1 #1' })).toHaveAttribute(
      'src',
      uploads('scale_small', 'issue-1.jpg'),
    )
    expect(screen.getByRole('img', { name: 'Cover for Series 2 #2' })).toHaveAttribute(
      'src',
      uploads('scale_small', 'issue-2.jpg'),
    )
  })

  it('keeps a non-provider or unrecognised URL exactly as stored', () => {
    render(
      <ReadingListCoverStrip
        issueIds={[3, 4]}
        cardsByIssue={
          new Map([
            [3, card(3, 'https://images.example.test/cover-3.jpg')],
            [4, card(4, 'https://comicvine.gamespot.com/a/uploads/square_avatar/cover-4.jpg')],
          ])
        }
        label="Covers in Julix"
      />,
    )

    expect(screen.getByRole('img', { name: 'Cover for Series 3 #3' })).toHaveAttribute(
      'src',
      'https://images.example.test/cover-3.jpg',
    )
    expect(screen.getByRole('img', { name: 'Cover for Series 4 #4' })).toHaveAttribute(
      'src',
      'https://comicvine.gamespot.com/a/uploads/square_avatar/cover-4.jpg',
    )
  })

  it('omits missing covers instead of rendering an empty request', () => {
    const missing = card(5, '')
    delete missing.cover_image_url
    render(
      <ReadingListCoverStrip issueIds={[5]} cardsByIssue={new Map([[5, missing]])} label="Covers in Julix" />,
    )
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
    expect(screen.queryByTestId('reading-list-cover-strip')).not.toBeInTheDocument()
  })
})
