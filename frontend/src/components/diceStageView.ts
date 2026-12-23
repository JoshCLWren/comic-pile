/**
 * The canvas covers the die's own box, and the whole Roll stage while a die is
 * thrown (#7522). The box always sets the framing.
 */
export interface DiceStageView {
  width: number
  height: number
  /** Canvas corner relative to the corner of the die's box. */
  x: number
  y: number
  boxWidth: number
  boxHeight: number
}

export function readDiceStage(box: HTMLElement, thrown: boolean): DiceStageView {
  const [boxWidth, boxHeight] = [box.clientWidth, box.clientHeight]
  const own = { width: boxWidth, height: boxHeight, x: 0, y: 0, boxWidth, boxHeight }
  if (!thrown) return own
  const stage = box.closest('.roll-stage')?.getBoundingClientRect()
  if (!stage || stage.width < boxWidth || stage.height < boxHeight) return own
  const { left, top } = box.getBoundingClientRect()
  return {
    ...own,
    width: Math.floor(stage.width), height: Math.floor(stage.height),
    x: Math.round(stage.left - left), y: Math.round(stage.top - top),
  }
}

export function isSameView(a: DiceStageView, b: DiceStageView): boolean {
  return a.width === b.width && a.height === b.height && a.x === b.x && a.y === b.y
    && a.boxWidth === b.boxWidth && a.boxHeight === b.boxHeight
}
