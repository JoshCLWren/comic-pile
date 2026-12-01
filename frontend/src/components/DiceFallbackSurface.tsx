import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import type { ResolvedDiceFaceArt } from './diceFaceArt'
import type { DiceFaceArt } from './diceTypes'

interface DiceFallbackSurfaceProps {
  faceArt: readonly DiceFaceArt[] | null
  winningFace: ResolvedDiceFaceArt
}

/** Exact-identity surface shown when WebGL is unavailable or its context is lost. */
export function DiceFallbackSurface({ faceArt, winningFace }: DiceFallbackSurfaceProps) {
  return (
    <div
      data-testid="dice-3d-fallback"
      data-die-face={winningFace.face}
      data-issue-id={winningFace.issueId ?? ''}
      className="dice-3d-fallback-surface"
    >
      {faceArt !== null && winningFace.state === 'art' && winningFace.coverUrl ? (
        <ImageWithLoading
          src={coverUrlForDisplay(winningFace.coverUrl, 'compact') ?? ''}
          alt=""
          loading="eager"
          className="dice-3d-fallback-art"
        />
      ) : (
        <span className="dice-3d-fallback-label">{`Die face ${winningFace.face}`}</span>
      )}
      {faceArt !== null && (
        <span className="dice-3d-fallback-identity">
          {winningFace.identityLabel ?? `Face ${winningFace.face}`}
        </span>
      )}
    </div>
  )
}
