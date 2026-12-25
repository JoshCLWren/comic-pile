import { describe, expect, it } from 'vitest'
import { scrollAppUntil, type AppScrollState, type ScrollPage } from '../test/appScroll'

function bottomState(rootScrollHeight: number): AppScrollState {
  return {
    windowScrollY: 0,
    rootScrollTop: rootScrollHeight - 100,
    rootScrollHeight,
    rootClientHeight: 100,
    rootOverflowY: 'auto',
  }
}

// Minimal Playwright Page stand-in: 1-arg evaluate() reads scroll state,
// 2-arg evaluate() is a scrollAppTo call. Waits resolve immediately.
function fakePage(readState: () => AppScrollState, onScroll: () => void): ScrollPage {
  // SAFETY: one stand-in implementation serves both evaluate call shapes
  // (1-arg scroll-state read, 2-arg scrollAppTo call) and dispatches on
  // argument count; this cast bridges that dispatch to Playwright's
  // overloaded evaluate signature.
  const evaluate = (async (...args: unknown[]) => {
    if (args.length === 1) {
      return readState()
    }
    onScroll()
    return undefined
  }) as ScrollPage['evaluate']
  return {
    evaluate,
    getByTestId: () => ({ count: async () => 0 }),
    // Models the real wait: resolves only when the height has actually
    // grown past the argument, rejects (timeout) otherwise.
    waitForFunction: async (_pageFunction, previousHeight) => {
      if (!Number.isFinite(previousHeight)) {
        throw new TypeError('Expected a numeric previous scroll height')
      }
      // SAFETY: Number.isFinite above rejects non-numbers without coercion.
      if (readState().rootScrollHeight > (previousHeight as number)) {
        return { dispose: async () => undefined }
      }
      throw new Error('waitForFunction timed out')
    },
  }
}

describe('scrollAppUntil at the apparent bottom', () => {
  it('re-scrolls to the fresh bottom and polls until the lagging window paints', async () => {
    let scrolled = false
    let scrolls = 0
    const page = fakePage(() => bottomState(1000), () => {
      scrolled = true
      scrolls += 1
    })

    // Height never grows, so growth-waiting alone gives up; the target only
    // appears after a re-scroll to the fresh bottom.
    await scrollAppUntil(page, async () => scrolled, 'lagging window', 5)
    expect(scrolls).toBeGreaterThan(0)
  })

  it('keeps scrolling when the page grows during the settle wait', async () => {
    let reads = 0
    const readState = () => {
      reads += 1
      return bottomState(reads > 2 ? 1200 : 1000)
    }
    const page = fakePage(readState, () => undefined)

    // No scroll happens before the growth check, so resolving here proves
    // the grow-and-continue path survived the poll layered below it.
    await scrollAppUntil(page, async () => reads > 2, 'growing page', 5)
  })

  it('still throws for a genuinely absent target', async () => {
    const page = fakePage(() => bottomState(1000), () => undefined)

    await expect(scrollAppUntil(page, async () => false, 'absent', 5)).rejects.toThrow(
      'Timed out while scrolling the Queue page scroller: absent',
    )
  })
})
