/* Reading mode and quiz types (#7424). */

import type { components } from '../generated/openapi'

export type ReadingBandwidth = 'light' | 'balanced' | 'deep'
export type ReadingIntent = 'balanced' | 'momentum' | 'familiar' | 'explore' | 'random'

/** Wire state of the reading-mode operations, from the handler contract (#6764). */
export type ReadingModeState = components['schemas']['ReadingModeResponse']

export interface QuizAnswerOption {
  id: string
  label: string
  bandwidth?: ReadingBandwidth | null
  intent?: ReadingIntent | null
}

export interface QuizQuestion {
  id: string
  prompt: string
  answers: QuizAnswerOption[]
}
