import { cleanup, render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { beforeEach, expect, test } from 'vitest'
import Breadcrumbs from '../components/Breadcrumbs'
import {
  BREADCRUMB_STRUCTURED_DATA_SCRIPT_ID,
  removeStructuredDataScript,
} from '../seo/structuredData'

interface ListItemNode {
  '@type': string
  position: number
  name: string
  item?: string
}

interface BreadcrumbList {
  '@context': string
  '@type': string
  itemListElement: ListItemNode[]
}

function breadcrumbScript(): HTMLScriptElement | null {
  return document.head.querySelector<HTMLScriptElement>(
    `script#${BREADCRUMB_STRUCTURED_DATA_SCRIPT_ID}`,
  )
}

function visibleBreadcrumbLabels(): string[] {
  const nav = screen.getByRole('navigation', { name: 'Breadcrumb' })
  return Array.from(nav.querySelectorAll('li')).map(
    li => li.querySelector('a, [aria-current="page"]')?.textContent ?? '',
  )
}

beforeEach(() => {
  cleanup()
  removeStructuredDataScript(BREADCRUMB_STRUCTURED_DATA_SCRIPT_ID)
})

test('breadcrumb UI and BreadcrumbList schema agree', () => {
  render(
    <MemoryRouter initialEntries={['/thread/42']}>
      <Breadcrumbs items={[{ label: 'My Comics', to: '/queue' }, { label: 'Saga' }]} />
    </MemoryRouter>,
  )

  const nav = screen.getByRole('navigation', { name: 'Breadcrumb' })
  const links = Array.from(nav.querySelectorAll('a'))
  expect(links).toHaveLength(1)
  expect(links[0]?.textContent).toBe('My Comics')
  expect(links[0]?.getAttribute('href')).toBe('/queue')

  const current = nav.querySelector('[aria-current="page"]')
  expect(current?.textContent).toBe('Saga')

  const script = breadcrumbScript()
  expect(script).not.toBeNull()
  expect(script?.type).toBe('application/ld+json')
  // SAFETY: script.textContent is valid JSON from the scaffolded BreadcrumbList structure
  const schema = JSON.parse(script?.textContent ?? '') as BreadcrumbList
  expect(schema['@context']).toBe('https://schema.org')
  expect(schema['@type']).toBe('BreadcrumbList')
  expect(schema.itemListElement).toEqual([
    { '@type': 'ListItem', position: 1, name: 'My Comics', item: `${window.location.origin}/queue` },
    { '@type': 'ListItem', position: 2, name: 'Saga' },
  ])

  // The visible trail and the schema describe the same pages in the same order.
  const schemaNames = schema.itemListElement.map(node => node.name)
  expect(visibleBreadcrumbLabels()).toEqual(['My Comics', 'Saga'])
  expect(schemaNames).toEqual(['My Comics', 'Saga'])
})

test('unmounting the breadcrumb trail removes its schema', () => {
  const view = render(
    <MemoryRouter>
      <Breadcrumbs items={[{ label: 'History', to: '/history' }, { label: 'Session #7' }]} />
    </MemoryRouter>,
  )
  expect(breadcrumbScript()).not.toBeNull()

  view.unmount()
  expect(breadcrumbScript()).toBeNull()
})

test('re-rendering with new items updates the schema in place', () => {
  const view = render(
    <MemoryRouter>
      <Breadcrumbs items={[{ label: 'My Comics', to: '/queue' }, { label: 'Saga' }]} />
    </MemoryRouter>,
  )
  const firstScript = breadcrumbScript()

  view.rerender(
    <MemoryRouter>
      <Breadcrumbs items={[{ label: 'My Comics', to: '/queue' }, { label: 'Monstress' }]} />
    </MemoryRouter>,
  )

  const secondScript = breadcrumbScript()
  expect(secondScript).toBe(firstScript)
  // SAFETY: script.textContent is valid JSON from the scaffolded BreadcrumbList structure
  const schema = JSON.parse(secondScript?.textContent ?? '') as BreadcrumbList
  expect(schema.itemListElement.map(node => node.name)).toEqual(['My Comics', 'Monstress'])
})
