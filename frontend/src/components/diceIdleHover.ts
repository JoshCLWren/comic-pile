/** Idle-only input: neither the throw clock nor its winning pose uses this state. */
export function advanceIdleHover(
  state: { progress: number; x: number; y: number },
  pointer: { x: number; y: number } | null,
  elapsedMs: number,
) {
  const step = Math.max(0, elapsedMs) / 300
  state.progress = Math.max(0, Math.min(1, state.progress + (pointer ? step : -step)))
  const eased = state.progress ** 2 * (3 - 2 * state.progress)
  if (pointer) {
    state.x = Math.max(-1, Math.min(1, pointer.x))
    state.y = Math.max(-1, Math.min(1, pointer.y))
  }
  return { speed: 1 - 0.6 * eased, tiltX: state.y * eased * 0.06, tiltY: state.x * eased * 0.06 }
}
