import { afterEach, describe, expect, it } from 'vitest'
import { APP_SCROLL_ELEMENT_ID } from '../scroll/appScrollElement'
import { captureEditorViewport, restoreEditorViewport } from '../utils/readingListEditorViewport'

describe('Reading List editor viewport helper (#6925)', () => {
  afterEach(() => {
    document.getElementById(APP_SCROLL_ELEMENT_ID)?.remove()
  })

  it('captures the selected page and the app scroller offset', () => {
    const root = document.createElement('div')
    root.id = APP_SCROLL_ELEMENT_ID
    document.body.appendChild(root)
    root.scrollTop = 640

    const viewport = captureEditorViewport(1)

    expect(viewport).toEqual({ page: 1, scrollTop: 640 })
  })

  it('restores a captured offset without the page (discard reseeds the page)', () => {
    const root = document.createElement('div')
    root.id = APP_SCROLL_ELEMENT_ID
    document.body.appendChild(root)
    root.scrollTop = 640
    const viewport = captureEditorViewport(1)
    root.scrollTop = 0

    restoreEditorViewport(viewport)

    expect(root.scrollTop).toBe(640)
  })
})
