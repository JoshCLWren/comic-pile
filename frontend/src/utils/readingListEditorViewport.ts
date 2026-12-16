import { getAppScrollElement, readAppScrollOffset } from '../scroll/appScrollElement'

/**
 * The reader viewport a draft reseed must preserve: the selected entry page
 * and the app scroller offset (#6925).
 */
export interface EditorViewport {
  /** The selected entry page. */
  page: number
  /** The app scroller's current vertical offset. */
  scrollTop: number
}

/**
 * Record the reader's current viewport around a draft reseed: the selected
 * page and the app scroller offset.
 */
export function captureEditorViewport(page: number): EditorViewport {
  return { page, scrollTop: readAppScrollOffset() }
}

/**
 * Restore a recorded app scroller offset after a draft reseed.
 *
 * The reseed's page is applied by the caller via `viewport.page` when the
 * reseed preserves the reader's page; the app scroller offset is restored
 * either way because the reseed must not move the reader.
 */
export function restoreEditorViewport(viewport: EditorViewport): void {
  const scroller = getAppScrollElement()
  if (scroller) {
    scroller.scrollTop = viewport.scrollTop
  }
}
