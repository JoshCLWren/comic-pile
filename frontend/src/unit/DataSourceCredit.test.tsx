import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import DataSourceCredit, { comicVineSource, METRON_LICENCE_URL, metronSource } from '../components/DataSourceCredit'

describe('DataSourceCredit', () => {
  it('links to the comic ComicVine page when an issue id is known', () => {
    render(<DataSourceCredit sources={[comicVineSource('4000-12345')]} />)

    const link = screen.getByRole('link', { name: 'ComicVine' })
    expect(link).toHaveAttribute('href', 'https://comicvine.gamespot.com/issue/4000-12345/')
    expect(screen.getByTestId('data-source-credit')).toHaveTextContent('Data from ComicVine')
  })

  it('falls back to the ComicVine home page when no page address is available', () => {
    render(<DataSourceCredit sources={[comicVineSource(null)]} />)

    expect(screen.getByRole('link', { name: 'ComicVine' })).toHaveAttribute(
      'href',
      'https://comicvine.gamespot.com',
    )
  })

  it('can name more than one source', () => {
    render(
      <DataSourceCredit
        sources={[
          comicVineSource(null),
          { name: 'Example Source', href: 'https://example.com/source' },
        ]}
      />,
    )

    expect(screen.getByRole('link', { name: 'ComicVine' })).toHaveAttribute(
      'href',
      'https://comicvine.gamespot.com',
    )
    expect(screen.getByRole('link', { name: 'Example Source' })).toHaveAttribute(
      'href',
      'https://example.com/source',
    )
    expect(screen.getByTestId('data-source-credit')).toHaveTextContent(
      'Data from ComicVine and Example Source',
    )
  })

  it('names Metron and links to its CC BY-SA 4.0 licence', () => {
    render(<DataSourceCredit sources={[comicVineSource('4000-12345'), metronSource()]} />)

    const link = screen.getByRole('link', { name: 'Metron (CC BY-SA 4.0)' })
    expect(link).toHaveAttribute('href', METRON_LICENCE_URL)
    expect(METRON_LICENCE_URL).toBe('https://creativecommons.org/licenses/by-sa/4.0/')
    expect(screen.getByTestId('data-source-credit')).toHaveTextContent(
      'Data from ComicVine and Metron (CC BY-SA 4.0)',
    )
  })
})
