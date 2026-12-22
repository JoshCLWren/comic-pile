export interface ComicIdentityProps {
  coverUrl?: string | null
  issueId: number | null | undefined
  /**
   * False when the caller owns the cover block (the cover-forward direct-read
   * layout renders its own fixed-ratio cover). The provider surface keeps its
   * summary, credits, story arcs, discovery and metadata status without
   * rendering a second cover.
   */
  showCover?: boolean
  loadRelatedOnOpen?: boolean
  showPrediction?: boolean
  quietCreatorStatus?: boolean
  /**
   * True while a Roll is in flight or its result is still settling. Gates the
   * heavy creator-summaries and affinity reads to the settled result (#7491).
   */
  rollPending?: boolean
}
