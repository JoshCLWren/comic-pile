import type { IssueCard } from '../services/issueCardsApi'
import type { IssueIdentityResponse } from '../services/api-comicvine'

/** Build a minimal identity projection for the mapping action from the card batch. */
export function buildIdentity(card: IssueCard | null | undefined, threadTitle: string): IssueIdentityResponse | undefined {
  if (!card) return undefined
  const state = card.mapping_state.trim().toLowerCase()
  return {
    issue_id: card.issue_id,
    thread_id: card.thread_id,
    thread_title: card.thread_title || threadTitle,
    has_confirmed_identity: card.has_confirmed_identity,
    comicvine_issue_id: card.comicvine_issue_id ?? null,
    confirmed_mappings: [],
    candidate_mappings: [],
    has_unresolved: !card.has_confirmed_identity && state !== 'unmapped' && state !== 'none',
  }
}
