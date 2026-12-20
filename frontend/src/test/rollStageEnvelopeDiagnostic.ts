/**
 * TEMPORARY (STEER-36 diagnostic, remove before any fix commit).
 *
 * Prints the rotation envelope per frame twice: once with the helper's painted
 * rule and once for the die-only connected region. The output separates
 * ambient pixels counted as die from a die that is itself too large.
 */
import type { TestInfo } from '@playwright/test'
import type { CanvasProjection, EnvelopeSummary } from './rollStageGeometry'

const round = (value: number, digits = 3): number => Number(value.toFixed(digits))

function roundRect(rect: CanvasProjection['bounds']) {
  return {
    left: round(rect.left, 1),
    top: round(rect.top, 1),
    right: round(rect.right, 1),
    bottom: round(rect.bottom, 1),
  }
}

function touchesEdge(rect: CanvasProjection['bounds'], frame: CanvasProjection['frame']): boolean {
  return rect.left <= 0 || rect.top <= 0 || rect.right >= frame.width || rect.bottom >= frame.height
}

export async function printEnvelopeDiagnostic(
  testInfo: TestInfo,
  context: { viewport: string; die: number },
  samples: CanvasProjection[],
  summary: EnvelopeSummary,
): Promise<void> {
  const painted = samples.map((sample) => sample.extent)
  const dieOnly = samples.map((sample) => sample.diag.dieExtent)
  const maxFrame = painted.indexOf(Math.max(...painted))
  const dieMaxFrame = dieOnly.indexOf(Math.max(...dieOnly))
  const atMax = samples[maxFrame]
  const record = {
    viewport: context.viewport,
    die: context.die,
    canvas: `${round(summary.frame.width, 0)}x${round(summary.frame.height, 0)}`,
    envelope: round(summary.envelope),
    dieOnlyEnvelope: round(Math.max(...dieOnly)),
    faceMin: round(summary.faceMin),
    maxFrame,
    dieMaxFrame,
    clippedAll: summary.clipped,
    clippedDieOnly: samples.some((sample) => touchesEdge(sample.diag.dieBounds, sample.frame)),
    framesWithOutsidePixels: samples.filter((sample) => sample.diag.outsidePixels > 0).length,
    atMax: {
      allBounds: roundRect(atMax.bounds),
      dieBounds: roundRect(atMax.diag.dieBounds),
      diePixels: atMax.diag.diePixels,
      outsidePixels: atMax.diag.outsidePixels,
      edgeTouch: atMax.diag.edgeTouch,
    },
    seriesAll: painted.map((value, index) => `${index}:${round(value)}`).join(','),
    seriesDie: dieOnly.map((value, index) => `${index}:${round(value)}`).join(','),
  }
  const line = JSON.stringify(record)
  console.log(`ENVELOPE_DIAG ${line}`)
  testInfo.annotations.push({ type: 'envelope-diagnostic', description: line })
}
