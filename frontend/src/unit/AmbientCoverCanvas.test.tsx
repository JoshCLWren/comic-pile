import { planCreatorExhibit } from '../components/ambientCoverPlan'
import { render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import AmbientCoverCanvas, {
  AMBIENT_CANVAS_MAX_TILES,
  AMBIENT_CANVAS_MIN_TILE_WIDTH,
  AMBIENT_CANVAS_TILE_ASPECT,
  AMBIENT_CANVAS_TILE_GAP,
  planAmbientGrid,
  type AmbientCoverReference,
} from '../components/AmbientCoverCanvas'

const SIZES: Array<[number, number]> = [
  [1280, 800],
  [390, 844],
  [4000, 4000],
  [312, 300],
  [1000, 200],
  [200, 1000],
  [72, 72],
]

function covers(count: number): AmbientCoverReference[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `cover-${index + 1}`,
    coverUrl: `https://example.com/covers/cover-${index + 1}.jpg`,
  }))
}

function tileSrcs(container: HTMLElement): string[] {
  return Array.from(container.querySelectorAll<HTMLImageElement>('img')).map(
    (image) => image.getAttribute('src') ?? '',
  )
}

describe('planAmbientGrid', () => {
  it('pins the exported tile constants', () => {
    expect(AMBIENT_CANVAS_MAX_TILES).toBe(64)
    expect(AMBIENT_CANVAS_TILE_ASPECT).toBe(1.5)
    expect(AMBIENT_CANVAS_TILE_GAP).toBe(6)
    expect(AMBIENT_CANVAS_MIN_TILE_WIDTH).toBe(72)
  })

  it.each(SIZES)('fits %ipx by %ipx exactly wide with no horizontal overflow', (width, height) => {
    const plan = planAmbientGrid(width, height)
    expect(plan).not.toBeNull()
    if (!plan) return
    const gridWidth = plan.columns * plan.tileWidth + (plan.columns - 1) * plan.gap
    expect(gridWidth).toBeCloseTo(width, 6)
    expect(plan.gap).toBe(AMBIENT_CANVAS_TILE_GAP)
  })

  it.each(SIZES)('keeps the 2:3 portrait aspect at %ipx by %ipx', (width, height) => {
    const plan = planAmbientGrid(width, height)
    expect(plan).not.toBeNull()
    if (!plan) return
    expect(plan.tileHeight / plan.tileWidth).toBeCloseTo(AMBIENT_CANVAS_TILE_ASPECT, 6)
  })

  it.each(SIZES)('never exceeds the 64-tile cap at %ipx by %ipx', (width, height) => {
    const plan = planAmbientGrid(width, height)
    expect(plan).not.toBeNull()
    if (!plan) return
    expect(plan.tileCount).toBeLessThanOrEqual(AMBIENT_CANVAS_MAX_TILES)
    expect(plan.tileCount).toBe(plan.columns * plan.rows)
  })

  it.each(SIZES)('keeps tiles at least 72px wide at %ipx by %ipx', (width, height) => {
    const plan = planAmbientGrid(width, height)
    expect(plan).not.toBeNull()
    if (!plan) return
    expect(plan.tileWidth).toBeGreaterThanOrEqual(AMBIENT_CANVAS_MIN_TILE_WIDTH - 1e-9)
  })

  it.each(SIZES)('bleeds symmetrically above and below at %ipx by %ipx', (width, height) => {
    const plan = planAmbientGrid(width, height)
    expect(plan).not.toBeNull()
    if (!plan) return
    const gridHeight = plan.rows * plan.tileHeight + (plan.rows - 1) * plan.gap
    expect(gridHeight).toBeGreaterThanOrEqual(height)
    expect(plan.offsetY).toBeLessThanOrEqual(0)
    // The grid is shifted up by -offsetY; the amount spilling past the bottom
    // edge equals the amount spilling past the top.
    const topBleed = -plan.offsetY
    const bottomBleed = gridHeight + plan.offsetY - height
    expect(bottomBleed).toBeCloseTo(topBleed, 6)
  })

  it('plans the desktop and mobile fixture sizes deterministically', () => {
    expect(planAmbientGrid(1280, 800)).toMatchObject({ columns: 11, rows: 5, tileCount: 55 })
    expect(planAmbientGrid(390, 844)).toMatchObject({ columns: 5, rows: 8, tileCount: 40 })
    expect(planAmbientGrid(312, 300)).toMatchObject({ columns: 4, rows: 3, tileCount: 12 })
  })

  it('clamps a degenerate tall canvas to one capped column', () => {
    const plan = planAmbientGrid(100, 10000)
    expect(plan).not.toBeNull()
    if (!plan) return
    expect(plan.columns).toBe(1)
    expect(plan.rows).toBe(AMBIENT_CANVAS_MAX_TILES)
    expect(plan.tileCount).toBe(AMBIENT_CANVAS_MAX_TILES)
    expect(plan.offsetY).toBe(0)
    expect(plan.tileHeight).toBeCloseTo(150.34375, 6)
    expect(plan.tileWidth).toBeCloseTo(100.22916666666667, 6)
  })

  it.each([
    [0, 100],
    [100, 0],
    [0, 0],
    [-1, 100],
    [100, -5],
    [Number.NaN, 100],
    [100, Number.NaN],
    [Number.POSITIVE_INFINITY, 100],
    [100, Number.POSITIVE_INFINITY],
    [Number.NEGATIVE_INFINITY, 100],
  ])('returns null for a zero, negative or non-finite size (%s by %s)', (width, height) => {
    expect(planAmbientGrid(width, height)).toBeNull()
  })
})

describe('AmbientCoverCanvas', () => {
  it('quietly falls back to the theme background when there are no covers', () => {
    render(<AmbientCoverCanvas covers={[]} width={312} height={300} />)

    const canvas = screen.getByTestId('ambient-cover-canvas')
    expect(canvas).toHaveAttribute('data-state', 'empty')
    expect(canvas).toHaveAttribute('aria-hidden', 'true')
    expect(screen.queryAllByTestId('ambient-cover-tile')).toHaveLength(0)
    expect(canvas.querySelectorAll('img')).toHaveLength(0)
  })

  it('falls back when every cover reference has no usable URL', () => {
    render(
      <AmbientCoverCanvas
        covers={[
          { id: 1, coverUrl: null },
          { id: 2, coverUrl: '' },
          { id: 3, coverUrl: undefined },
        ]}
        width={312}
        height={300}
      />,
    )

    expect(screen.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'empty')
    expect(screen.queryAllByTestId('ambient-cover-tile')).toHaveLength(0)
  })

  it('renders bounded lazy low-priority decorative tiles via the compact variant', () => {
    const { container } = render(
      <AmbientCoverCanvas
        covers={[
          {
            id: 1,
            coverUrl: 'https://comicvine.gamespot.com/a/uploads/original/1/cover-1.jpg',
          },
          ...covers(3).map((cover, index) => ({
            id: `cover-${index + 2}`,
            coverUrl: `https://example.com/covers/cover-${index + 2}.jpg`,
          })),
        ]}
        width={312}
        height={300}
      />,
    )

    const canvas = screen.getByTestId('ambient-cover-canvas')
    expect(canvas).toHaveAttribute('data-state', 'ready')
    expect(canvas).toHaveAttribute('aria-hidden', 'true')

    const tiles = screen.getAllByTestId('ambient-cover-tile')
    expect(tiles).toHaveLength(12)
    expect(tiles.length).toBeLessThanOrEqual(AMBIENT_CANVAS_MAX_TILES)

    const images = Array.from(container.querySelectorAll<HTMLImageElement>('img'))
    expect(images).toHaveLength(12)
    expect(images[0]).toHaveAttribute(
      'src',
      'https://comicvine.gamespot.com/a/uploads/scale_small/1/cover-1.jpg',
    )
    for (const image of images) {
      expect(image).toHaveAttribute('loading', 'lazy')
      expect(image).toHaveAttribute('fetchpriority', 'low')
      expect(image).toHaveAttribute('alt', '')
    }
  })

  it.each([12, 20])('never repeats a cover with a pool of %i for 12 tiles', (count) => {
    const { container } = render(
      <AmbientCoverCanvas covers={covers(count)} width={312} height={300} />,
    )

    const srcs = tileSrcs(container)
    expect(srcs).toHaveLength(12)
    expect(new Set(srcs).size).toBe(12)
  })

  it('offsets the cycle per row so neighbours never share a cover from a short pool', () => {
    // 312x300 plans 4 columns x 3 rows. A 4-cover pool divides the column
    // count evenly, so a plain index cycle would stack each cover directly
    // above itself in the next row.
    const { container } = render(
      <AmbientCoverCanvas covers={covers(4)} width={312} height={300} />,
    )

    const srcs = tileSrcs(container)
    expect(srcs).toHaveLength(12)
    const order = srcs.map((src) => Number(src?.match(/cover-(\d+)\.jpg/)?.[1]) - 1)
    expect(order).toEqual([0, 1, 2, 3, 1, 2, 3, 0, 2, 3, 0, 1])
    for (let row = 0; row < 3; row += 1) {
      for (let column = 0; column < 4; column += 1) {
        const index = row * 4 + column
        if (column < 3) expect(srcs[index]).not.toBe(srcs[index + 1])
        if (row < 2) expect(srcs[index]).not.toBe(srcs[index + 4])
      }
    }
  })

  it('collapses duplicate provider URLs to one distinct reference', () => {
    const { container } = render(
      <AmbientCoverCanvas
        covers={[
          { id: 1, coverUrl: 'https://example.com/covers/dup.jpg' },
          { id: 2, coverUrl: 'https://example.com/covers/dup.jpg' },
          { id: 3, coverUrl: 'https://example.com/covers/other.jpg' },
        ]}
        width={312}
        height={300}
      />,
    )

    const srcs = tileSrcs(container)
    expect(new Set(srcs)).toEqual(
      new Set(['https://example.com/covers/dup.jpg', 'https://example.com/covers/other.jpg']),
    )
  })
})

function creatorCovers(count: number, creator = 'a') {
  return Array.from({ length: count }, (_, id) => ({
    id,
    coverUrl: 'https://comicvine.gamespot.com/a/uploads/original/' + creator + '/' + id + '.jpg',
  }))
}

describe('planCreatorExhibit', () => {
  it.each([0, 1, 5])('rejects %i usable covers even with extra IDs', (count) => {
    const art = creatorCovers(count)
    expect(planCreatorExhibit(1536, 784, [
      ...art,
      ...art.map(({ id, coverUrl }) => ({
        id: id + 100,
        coverUrl: coverUrl.replace('original', 'scale_small'),
      })),
      { id: 80, coverUrl: 'javascript:void(0)' },
      { id: 81, coverUrl: null },
      { id: 82, coverUrl: '  ' },
    ])).toEqual({ state: 'unavailable' })
  })

  it.each([6, 7, 15, 32, 64])('tiles %i covers evenly without adjacent repeats', (count) => {
    const art = creatorCovers(count)
    for (const [width, height] of [
      [1536, 784], [390, 844], [1920, 1080], [1920, 900], [1169, 499], [54, 900], [8000, 4000],
    ]) {
      const plan = planCreatorExhibit(width, height, art)
      expect(plan).toEqual(planCreatorExhibit(width, height, art))
      if (plan.state !== 'ready') throw new Error('Expected an eligible exhibit')
      const { columns, rows, tileWidth, tileHeight, gap, offsetY, tileCount } = plan.grid
      expect(columns * tileWidth + (columns - 1) * gap).toBeCloseTo(width)
      expect(tileHeight).toBeCloseTo(tileWidth * 1.5)
      expect(rows * tileHeight + (rows - 1) * gap + offsetY * 2).toBeCloseTo(height)
      expect(offsetY).toBeLessThanOrEqual(0)
      expect(tileCount).toBeLessThanOrEqual(64)
      expect(plan.tiles).toHaveLength(rows * columns)
      const urls = plan.tiles.map(tile => tile.src)
      expect(new Set(urls.slice(0, count)).size).toBe(Math.min(tileCount, count))
      const counts = art.map(({ coverUrl }) =>
        urls.filter(url => url === coverUrl.replace('original', 'scale_small')).length)
      expect(Math.max(...counts) - Math.min(...counts)).toBeLessThanOrEqual(1)
      urls.forEach((url, index) => {
        if (index % columns) expect(url).not.toBe(urls[index - 1])
        if (index >= columns) expect(url).not.toBe(urls[index - columns])
      })
    }
  })

  it.each([[2000, 24, false], [6000, 64, true]])(
    'fits a full tile at 54 × %i whenever the hard cap permits',
    (height, rows, overflow) => {
      const art = creatorCovers(6)
      const plan = planCreatorExhibit(54, height, art)
      if (plan.state !== 'ready') throw new Error('Expected eligible exhibit')
      expect(plan.grid).toMatchObject({ columns: 1, rows, tileCount: rows })
      expect(plan.grid.tileWidth > 54).toBe(overflow)
      const coverage = plan.grid.rows * plan.grid.tileHeight + (plan.grid.rows - 1) * plan.grid.gap
      expect(coverage).toBeGreaterThanOrEqual(height)
      expect(new Set(plan.tiles.map(tile => tile.src)).size).toBe(6)
    },
  )

  it('enlarges sparse scenes, maximizes rich scenes and isolates creators on resize', () => {
    const sparse = planCreatorExhibit(1920, 1080, creatorCovers(6))
    const full = planCreatorExhibit(1920, 1080, creatorCovers(64))
    const resized = planCreatorExhibit(390, 844, creatorCovers(7, 'b'))
    if (sparse.state !== 'ready' || full.state !== 'ready' || resized.state !== 'ready') {
      throw new Error('Expected eligible exhibits')
    }
    expect(sparse.grid.tileWidth).toBeGreaterThan(full.grid.tileWidth)
    expect(full.grid).toEqual(planAmbientGrid(1920, 1080))
    expect(resized.tiles.every(tile => tile.src.includes('/scale_small/b/'))).toBe(true)
    expect(planCreatorExhibit(0, 844, creatorCovers(6))).toEqual({ state: 'unavailable' })
  })
})
