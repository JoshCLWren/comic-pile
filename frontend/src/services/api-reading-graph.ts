/**
 * Read-only prospective reading graph used while adopting a CBL source (#4020).
 *
 * The graph is computed by the server from the same canonical Reading List evaluator and cycle
 * validator that execute the reading list (#1615, #4016, #4017, #4019). This
 * module never re-derives eligibility: it only transports the server's series
 * nodes, conflict questions, and the prospective effects of each choice. The
 * browser must never invent a second interpretation of the overlap rule.
 *
 * The endpoint contract belongs to #4019 (`Reading graph preview API`). Until it
 * ships, a missing preview endpoint is a soft failure in the adoption flow: the
 * page keeps the existing one-decision commit path and warns that overlap
 * guidance is unavailable.
 */

import type { components } from '../generated/openapi'
import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'

/** Exact Comic Vine series/volume identity plus its reader-facing label parts. */
export type ReadingGraphSeriesReference = components['schemas']['NativeReadingGraphSeriesReference']

/** One concrete comic the graph may name as waiting or rollable. */
export type ReadingGraphIssueReference = components['schemas']['NativeReadingGraphIssueReference']

/** Whether a series can keep rolling, is held, or is partly held. */
export type ReadingGraphSeriesState = components['schemas']['NativeReadingGraphSeriesNode']['state']

/** One series node of the prospective graph. */
export type ReadingGraphSeriesNode = components['schemas']['NativeReadingGraphSeriesNode']

/** The reader's answer to one genuine series conflict. */
export type ReadingGraphOverlapChoiceId =
  components['schemas']['NativeReadingGraphOverlapChoice']['choice']

/** Server-provided prospective effect of one answer, before it is saved. */
export type ReadingGraphChoiceEffect = components['schemas']['NativeReadingGraphChoiceEffect']

/** One genuine conflict between two exact volumes in the prospective list. */
export type ReadingGraphOverlap = components['schemas']['NativeReadingGraphOverlap']

/** A cycle or invalid relationship the server rejected before any write. */
export type ReadingGraphCycleError = components['schemas']['NativeReadingGraphCycleError']

/** Complete read-only graph preview for one source selection. */
export type ReadingGraphPreview = components['schemas']['NativeReadingGraphPreview']

/** One answer the reader has already made in this preview session. */
export type ReadingGraphOverlapChoice =
  components['schemas']['NativeReadingGraphOverlapChoice']

/** Read-only request for a prospective graph: selected positions plus answers. */
export type ReadingGraphPreviewRequest =
  components['schemas']['NativeReadingGraphPreviewRequest']

/**
 * Build the reading-graph service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every request.
 * @returns The reading-graph service bound to `client`.
 */
export function createReadingGraphApi(client: HttpClient) {
  return {
    /**
     * Preview the prospective graph for the current CBL selection.
     *
     * The call is read-only: it never writes owned state, list membership, or
     * overlap decisions. Answers are echoed back so the server can explain
     * their effects before the reader commits. The registered v2 operation is
     * the `previewReadingGraph` custom method on the `cblSources` collection
     * (#6504), which delegates to the same canonical preview handler.
     */
    preview: (sourceListId: number, request: ReadingGraphPreviewRequest) =>
      typedOperation(client, 'post', '/api/v2/cblSources/{source_id}:previewReadingGraph', {
        path: { source_id: sourceListId },
        body: request,
      }),
  }
}

export const readingGraphApi = createReadingGraphApi(defaultHttpClient())

export type ReadingGraphProblemIssue = components['schemas']['ReadingGraphIssue']
export type ReadingGraphProblemEdge = components['schemas']['ReadingGraphEdge']
export type ReadingGraphProblemCycle = components['schemas']['ReadingGraphCycle']
export type ReadingGraphResponse = components['schemas']['ReadingGraphResponse']
export type ReadingGraphRepairOption = components['schemas']['ReadingGraphRepairOption']
export type ReadingGraphRepairRequest = components['schemas']['ReadingGraphRepairRequest']
export type ReadingGraphRepairResponse = components['schemas']['ReadingGraphRepairResponse']

export function createReadingGraphProblemApi(client: HttpClient) {
  return {
    /**
     * Read the canonical owner-scoped graph, including any persisted cycle.
     *
     * @returns The graph status, cycle paths, and safe repair options.
     */
    getGraph: () => typedOperation(client, 'get', '/api/v2/reading-graph', {}),
    /**
     * Preview (default) or apply one constraint repair.
     *
     * @param request - The selected server-offered repair.
     * @returns The remaining graph and whether the repair was applied.
     */
    repair: (request: ReadingGraphRepairRequest) =>
      typedOperation(client, 'post', '/api/v2/reading-graph/repairs', { body: request }),
  }
}

export const readingGraphProblemApi = createReadingGraphProblemApi(defaultHttpClient())
