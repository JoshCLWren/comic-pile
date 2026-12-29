import { render, screen, within } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import MetronPublishingFacts from '../components/MetronPublishingFacts'
import { METRON_LICENCE_URL } from '../components/DataSourceCredit'
import type { MetronIssueFacts } from '../components/MetronPublishingFacts'

const fullFacts: MetronIssueFacts = {
  metron_issue_id: 9001,
  price: '3.99',
  page_count: 32,
  barcode: '001234567890',
  variants: [9002, 9003],
  reprints: [9100],
}

describe('MetronPublishingFacts', () => {
  it('renders each Metron fact and a credit naming Metron and linking to its licence', () => {
    render(<MetronPublishingFacts facts={fullFacts} />)

    const section = screen.getByRole('region', { name: 'Metron publishing facts' })
    expect(within(section).getByText('Price')).toBeInTheDocument()
    expect(within(section).getByText('$3.99')).toBeInTheDocument()
    expect(within(section).getByText('Pages')).toBeInTheDocument()
    expect(within(section).getByText('32 pages')).toBeInTheDocument()
    expect(within(section).getByText('Barcode')).toBeInTheDocument()
    expect(within(section).getByText('001234567890')).toBeInTheDocument()
    expect(within(section).getByText('Variants')).toBeInTheDocument()
    expect(within(section).getByText('#9002')).toBeInTheDocument()
    expect(within(section).getByText('#9003')).toBeInTheDocument()
    expect(within(section).getByText('Reprints')).toBeInTheDocument()
    expect(within(section).getByText('#9100')).toBeInTheDocument()

    const credit = within(section).getByTestId('data-source-credit')
    expect(credit).toHaveTextContent('Metron (CC BY-SA 4.0)')
    expect(within(credit).getByRole('link', { name: 'Metron (CC BY-SA 4.0)' })).toHaveAttribute(
      'href',
      METRON_LICENCE_URL,
    )
  })

  it('renders only the facts we have and omits empty rows', () => {
    render(
      <MetronPublishingFacts
        facts={{
          metron_issue_id: 9001,
          price: null,
          page_count: 1,
          barcode: null,
          variants: [],
          reprints: [9100],
        }}
      />,
    )

    const section = screen.getByTestId('metron-publishing-facts')
    expect(within(section).queryByText('Price')).not.toBeInTheDocument()
    expect(within(section).queryByText('Barcode')).not.toBeInTheDocument()
    expect(within(section).queryByText('Variants')).not.toBeInTheDocument()
    expect(within(section).getByText('1 page')).toBeInTheDocument()
    expect(within(section).getByText('#9100')).toBeInTheDocument()
    expect(within(section).getByTestId('data-source-credit')).toBeInTheDocument()
  })

  it('renders nothing when no Metron facts are known', () => {
    const { container } = render(
      <MetronPublishingFacts
        facts={{
          metron_issue_id: 9001,
          price: null,
          page_count: null,
          barcode: null,
          variants: [],
          reprints: [],
        }}
      />,
    )
    expect(container).toBeEmptyDOMElement()
  })

  it('renders nothing when the facts read is null', () => {
    const { container } = render(<MetronPublishingFacts facts={null} />)
    expect(container).toBeEmptyDOMElement()
  })
})
