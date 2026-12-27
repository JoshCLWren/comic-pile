/** Move keyboard focus to a newly opened inline rating editor in a scrolling sheet. */
export function focusRatingPanel(panel: HTMLDivElement | null) {
  panel?.focus({ preventScroll: true })
  panel?.scrollIntoView?.({ block: 'nearest' })
}
