import { useState } from 'react'
import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay, coverUrlForHeroFallback } from '../utils/coverImageSource'
import type { ResolvedDiceFaceArt } from './diceFaceArt'
import {
  diceSpecialFaceAriaLabel,
  diceSpecialFaceLabel,
  diceSpecialFaceTargetLabel,
  getDiceSpecialFaceSymbol,
  type DiceSpecialFaceKind,
} from './diceSpecialFaces'
import type { DiceFaceArt } from './diceTypes'

interface DiceFallbackSurfaceProps {
  faceArt: readonly DiceFaceArt[] | null
  winningFace: ResolvedDiceFaceArt
}

/** Shared stroke mark for a typed special face; the atlas paints the same paths. */
export function DiceSpecialFaceIcon({ kind }: { kind: DiceSpecialFaceKind }) {
  return (
    <svg
      data-testid="dice-special-face-icon"
      data-special-face={kind}
      viewBox="0 0 100 100"
      aria-hidden="true"
      focusable="false"
      className="dice-special-face-icon"
    >
      {getDiceSpecialFaceSymbol(kind).map((path, index) => (
        path.closed ? (
          <polygon
            key={index}
            points={path.points.map(([x, y]) => `${x * 100},${y * 100}`).join(' ')}
            fill="none"
            stroke="currentColor"
            strokeWidth={5.5}
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        ) : (
          <polyline
            key={index}
            points={path.points.map(([x, y]) => `${x * 100},${y * 100}`).join(' ')}
            fill="none"
            stroke="currentColor"
            strokeWidth={5.5}
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        )
      ))}
    </svg>
  )
}

function FallbackCover({ coverUrl }: { coverUrl: string }) {
  const [retry, setRetry] = useState(false)
  const hero = coverUrlForDisplay(coverUrl, 'hero') ?? coverUrl
  const featured = coverUrlForHeroFallback(coverUrl)
  return (
    <ImageWithLoading
      src={retry && featured !== null ? featured : hero}
      alt=""
      loading="eager"
      fetchPriority="high"
      className="dice-3d-fallback-art"
      onError={featured !== null && !retry ? () => setRetry(true) : undefined}
    />
  )
}

/** Exact-identity surface shown when WebGL is unavailable or its context is lost. */
export function DiceFallbackSurface({ faceArt, winningFace }: DiceFallbackSurfaceProps) {
  const action = winningFace.state === 'action' ? winningFace.action ?? null : null
  const identityLabel = action
    ? diceSpecialFaceTargetLabel(action) ?? diceSpecialFaceLabel(action)
    : winningFace.identityLabel ?? `Face ${winningFace.face}`

  return (
    <div
      data-testid="dice-3d-fallback"
      data-die-face={winningFace.face}
      data-face-state={winningFace.state}
      data-action-kind={action?.kind}
      data-issue-id={winningFace.issueId ?? ''}
      className="dice-3d-fallback-surface"
    >
      {action ? (
        <span
          className="dice-3d-fallback-action"
          role="img"
          aria-label={diceSpecialFaceAriaLabel(action)}
        >
          <DiceSpecialFaceIcon kind={action.kind} />
          <span className="dice-3d-fallback-action-label">{diceSpecialFaceLabel(action)}</span>
        </span>
      ) : faceArt !== null && winningFace.state === 'art' && winningFace.coverUrl ? (
        <FallbackCover key={winningFace.coverUrl} coverUrl={winningFace.coverUrl} />
      ) : (
        <span className="dice-3d-fallback-label">{`Die face ${winningFace.face}`}</span>
      )}
      {faceArt !== null && (
        <span className="dice-3d-fallback-identity">
          {identityLabel}
        </span>
      )}
    </div>
  )
}
