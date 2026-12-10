import { expect, test } from './fixtures'
import { scrollAppTo, waitForQueueReady } from './helpers'

/**
 * Queue acceptance for a partial series-mapping commit (#6346).
 *
 * The backend proves that every approved identity persists and that available
 * covers become readable through the maintenance projection. This browser
 * test covers the reader-facing half: the missing-covers filter and the scroll
 * anchor survive a reload instead of dropping the reader at the top of an
 * unfiltered Queue.
 */
test.describe('series mapping partial success in Queue (#6346)', () => {
  test('keeps the missing-covers filter and scroll anchor across a reload', async ({
    authenticatedWithLargeQueuePage: page,
  }) => {
    page.on('console', (msg) => console.log('BROWSER ' + msg.text()))
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)

    const missingCovers = page.getByRole('button', { name: 'Missing covers' })
    await missingCovers.click()
    await expect(missingCovers).toHaveAttribute('aria-pressed', 'true')

    await page.evaluate(() => {
      const root = document.getElementById('root')!
      const desc = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop')!
      Object.defineProperty(root, 'scrollTop', {
        configurable: true,
        get() {
          return desc.get!.call(this)
        },
        set(value) {
          console.log('SET scrollTop ' + value + ' STACK ' + new Error().stack)
          desc.set!.call(this, value)
        },
      })
    })
    // End any in-flight route restore watch before moving programmatically;
    // a real wheel gesture would do the same for the reader.
    await page.evaluate(() => window.dispatchEvent(new Event('wheel')))
    // Move away from the top so a lost restore is unambiguous.
    await scrollAppTo(page, 900)
    const samples = await page.evaluate(() => {
      const root = document.getElementById('root')
      const out: number[] = []
      return new Promise<number[]>((resolve) => {
        let frames = 0
        const tick = () => {
          out.push(root?.scrollTop ?? -1)
          if (++frames < 12) requestAnimationFrame(tick)
          else resolve(out)
        }
        requestAnimationFrame(tick)
      })
    })
    console.log('DEBUG samples ' + JSON.stringify(samples))
    await expect
      .poll(() =>
        page.evaluate(() => document.getElementById('root')?.scrollTop ?? 0),
      )
      .toBeGreaterThan(0)
    const offsetBeforeReload = await page.evaluate(
      () => document.getElementById('root')?.scrollTop ?? 0,
    )
    // The restoration contract saves stable row anchors beside the raw offset.
    await expect
      .poll(() =>
        page.evaluate(() => {
          const store = JSON.parse(
            sessionStorage.getItem('comic-pile:scroll-positions') ?? '{}',
          )
          return store['/queue']?.anchors?.length ?? 0
        }),
      )
      .toBeGreaterThan(0)
    const savedAnchor = await page.evaluate(() => {
      const store = JSON.parse(
        sessionStorage.getItem('comic-pile:scroll-positions') ?? '{}',
      )
      // SAFETY: the anchor poll above proves the stored '/queue' entry exists
      // with at least one row anchor before this read, and the restoration
      // contract writes row-anchor ids as strings.
      return store['/queue'].anchors[0].id as string
    })

    await page.reload({ waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)

    // The filter is part of the reader's browse state and reloads with them.
    await expect(page.getByRole('button', { name: 'Missing covers' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    // The anchor restore lands back in the same region, not at the page top.
    await expect
      .poll(() => page.evaluate(() => document.getElementById('root')?.scrollTop ?? 0))
      .toBeGreaterThan(0)
    const offsetAfterReload = await page.evaluate(
      () => document.getElementById('root')?.scrollTop ?? 0,
    )
    expect(Math.abs(offsetAfterReload - offsetBeforeReload)).toBeLessThan(600)

    // The saved row anchor is rendered again, so restoration resolves to the
    // same comic instead of a different row at the same raw offset.
    await expect(
      page.locator(`[data-scroll-anchor="${savedAnchor}"]`),
    ).toHaveCount(1)
  })
})
