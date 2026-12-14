/* demo query keys (#6897): kept beside queryKeys.ts so demo changes edit only this file. */

export const demoKeys = {
  /**
   * Guest demo (#2757) keys. The demo reads seeded product-owned sample data
   * with no user identity, so the keys stay constant and are never
   * invalidated by account-scoped mutations.
   */
  all: ['demo'] as const,
  roll: () => ['demo', 'roll'] as const,
}
