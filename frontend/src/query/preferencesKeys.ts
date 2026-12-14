/* preferences query keys (#6897): kept beside queryKeys.ts so preferences changes edit only this file. */

export const preferencesKeys = {
  all: ['preferences'] as const,
  detail: () => ['preferences', 'detail'] as const,
}