import api from './api'
import { typedOperation } from './typedOperation'
import type { QuizQuestion, ReadingModeState } from '../types'

export const QUIZ_QUESTIONS: QuizQuestion[] = [
  {
    id: 'brainpower',
    prompt: 'How much brain do you have right now?',
    answers: [
      { id: 'easy', label: 'Easy', bandwidth: 'light' },
      { id: 'normal', label: 'Normal', bandwidth: 'balanced' },
      { id: 'substantial', label: 'Give me something substantial', bandwidth: 'deep' },
    ],
  },
  {
    id: 'pick',
    prompt: 'What kind of pick sounds good?',
    answers: [
      { id: 'momentum', label: 'Keep something going', intent: 'momentum' },
      { id: 'familiar', label: 'Something familiar', intent: 'familiar' },
      { id: 'explore', label: 'Something different', intent: 'explore' },
      { id: 'random', label: "Don't overthink it", intent: 'random' },
    ],
  },
]

export function getQuizQuestions(): QuizQuestion[] {
  return QUIZ_QUESTIONS
}

const path = '/api/v2/reading-mode'

export async function getReadingMode(): Promise<ReadingModeState> {
  return typedOperation(api, 'get', path, {})
}

export async function setReadingModeFromQuiz(
  answers: Record<string, string>,
): Promise<ReadingModeState> {
  return typedOperation(api, 'put', path, { body: { answers, source: 'quiz' } })
}

export async function setReadingModeManual(
  bandwidth: string,
  intent: string,
): Promise<ReadingModeState> {
  return typedOperation(api, 'put', path, { body: { bandwidth, intent, source: 'manual' } })
}

export async function dismissReadingModeSuggestion(): Promise<ReadingModeState> {
  return typedOperation(api, 'post', '/api/v2/reading-mode/suggestion-dismissals', {})
}

export async function suggestReadingMode(): Promise<ReadingModeState> {
  return typedOperation(api, 'post', '/api/v2/reading-mode/suggestions', {})
}
