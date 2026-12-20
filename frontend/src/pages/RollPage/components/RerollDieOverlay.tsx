import { RollDiceButton } from './RollDiceButton'
import type { DiceFaceArt, DiceLaunchContext, DiceSpinCommand } from '../../../components/diceTypes'
import type { RollLandingAnnouncement } from '../rollLandingTypes'

interface RerollDieOverlayProps {
  sides: number
  rolledResult: number | null
  isRolling: boolean
  faceArt: readonly DiceFaceArt[] | null
  spin: DiceSpinCommand | null
  launch: DiceLaunchContext | null
  reducedMotion: boolean
  announcement: RollLandingAnnouncement | null
  onSettled: (token: number, face: number) => void
}

export function RerollDieOverlay({
  sides,
  rolledResult,
  isRolling,
  faceArt,
  spin,
  launch,
  reducedMotion,
  announcement,
  onSettled,
}: RerollDieOverlayProps) {
  return (
    <div className="roll-reroll-die-overlay" data-testid="roll-reroll-die">
      <RollDiceButton
        sides={sides}
        value={Math.max(1, Math.min(rolledResult ?? 1, sides))}
        isRolling={isRolling}
        hasRolled={rolledResult != null}
        faceArt={faceArt}
        spin={spin}
        launch={launch}
        onSettled={onSettled}
        reducedMotion={reducedMotion}
        announcement={announcement}
        onRoll={() => {}}
      />
    </div>
  )
}
