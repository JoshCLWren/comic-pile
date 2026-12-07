/**
 * Synthetic API routes for the issue #4657 recovery journeys (#6160).
 *
 * The recovery endpoints a journey reads are served from one bounded route per
 * installer: each handler owns its endpoints by request path and defers
 * everything else down the Playwright handler chain, so a journey's own stubs
 * and the real authenticated backend stay reachable. Every payload is
 * synthetic — no real title, issue id or account identifier exists here.
 */
import type { Page } from '@playwright/test'
import {
  availableBoundary,
  repairedGraph,
  requestedIds,
  requestedThreadIds,
  syntheticIssueCard,
  SYNTHETIC_SERIES,
  type RecoveryBoundary,
  type RecoveryJourneyRequestBody,
  type RecoveryJourneyState,
  type RecoveryIssueCard,
  type RollFace,
} from './recoveryJourneyFixtures'

/** Synthetic response envelope returned by one owned recovery endpoint. */
export interface RecoveryJourneyResponse<TBody> {
  readonly status: number
  readonly body: TBody
}

/** Read a JSON request body; non-JSON bodies are not fixture candidates. */
function jsonBody(route: { request: () => { postDataJSON: () => unknown } }): RecoveryJourneyRequestBody | null {
  try {
    const parsed = route.request().postDataJSON() as RecoveryJourneyRequestBody | null
    // SAFETY: the synthetic recovery request contract keeps every field optional.
    return parsed ?? null
  } catch {
    return null
  }
}

export function recoveryResponse<TBody>(
  state: RecoveryJourneyState,
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
  respond: () => RecoveryJourneyResponse<TBody>,
): RecoveryJourneyResponse<TBody> | null {
  if (path.endsWith('/v2/reading-boundaries') && method === 'POST') {
    const threads: Record<number, RecoveryBoundary> = {}
    for (const threadId of requestedThreadIds(body)) {
      threads[threadId] = state.boundaries[threadId] ?? availableBoundary(threadId)
    }
    return recoveryResponse(state, path, method, body, () => ({
      status: 200,
      body: { evaluator: 'enabled', threads },
    }))
  }
  if (path.endsWith('/v2/issues/cards') && method === 'POST') {
    return recoveryResponse(state, path, method, body, () => ({
      status: 200,
      body: {
        items: requestedIds(body)
          .map((issueId) => state.cards[issueId])
          .filter((card): card is RecoveryIssueCard => card != null),
      },
    }))
  }
  // The Queue resolves crossover memberships for its rows in one bounded batch.
  // A synthetic thread is not owned by the reader, so the real endpoint answers
  // 404 and the shared browser-health fixture would fail the journey on that
  // expected outcome; the synthetic batch reports no groups instead.
  if (path.endsWith('/v2/reading-order-groups:resolveMemberships') && method === 'POST') {
    return recoveryResponse(state, path, method, body, () => ({ status: 200, body: {} }))
  }
  if (path.endsWith('/v2/reading-graph') && method === 'GET') {
    return recoveryResponse(state, path, method, body, () => ({ status: 200, body: state.graph }))
  }
  if (path.endsWith('/v2/reading-graph/repairs') && method === 'POST') {
    const confirm = body?.confirm === true
    if (!confirm) {
      state.repairPreviews += 1
      const preview = {
        applied: false,
        graph: state.graph,
        removed: 'Preview: the stored ordering rule would be removed. Nothing is saved yet.',
        status_after: 'ok',
        status_before: state.graph.status ?? 'cycle',
      }
      return recoveryResponse(state, path, method, body, () => ({ status: 200, body: preview }))
    }
    state.repairApplies += 1
    state.graph = repairedGraph()
    const applied = {
      applied: true,
      graph: state.graph,
      removed: 'Removed the stored ordering rule that formed the cycle.',
      status_after: 'ok',
      status_before: 'cycle',
    }
    return recoveryResponse(state, path, method, body, () => ({ status: 200, body: applied }))
  }
  if (path.endsWith('/v2/comicvine/search/series') && method === 'GET') {
    const volume = state.comicvineVolume ?? {
      comicvine_volume_id: 77001,
      name: SYNTHETIC_SERIES,
      publisher: 'Synthetic Press',
      start_year: 2024,
      issue_count: 2,
      site_detail_url: null,
      image: null,
    }
    const results = [volume]
    return recoveryResponse(state, path, method, body, () => ({
      status: 200,
      body: { query: 'synthetic', results, total_available: 1, offset: 0, limit: 20, has_more: false },
    }))
  }
  const identityMatch = /\/v2\/comicvine\/issues\/(\d+)\/identity(:confirm)?$/.exec(path)
  if (identityMatch && method === 'GET') {
    const confirmed = state.identityConfirmations > 0
    return recoveryResponse(state, path, method, body, () => ({
      status: 200,
      body: {
        issue_id: Number(identityMatch[1]),
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: confirmed,
        comicvine_issue_id: confirmed ? '88001' : null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }))
  }
  if (identityMatch?.[2] != null && method === 'POST') {
    state.identityConfirmations += 1
    // A committed confirmation also updates the batched card projection, the
    // same way the real recovery invalidation refreshes every surface.
    const confirmedIssueId = Number(identityMatch[1])
    const confirmedCard = state.cards[confirmedIssueId]
    if (confirmedCard) {
      state.cards[confirmedIssueId] = {
        ...confirmedCard,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        comicvine_issue_id: 88001,
        provider_issue_number: String(confirmedCard.issue_number),
      }
    }
    return recoveryResponse(state, path, method, body, () => ({
      status: 200,
      body: {
        issue_id: confirmedIssueId,
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: true,
        comicvine_issue_id: '88001',
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }))
  }
  if (/\/v2\/comicvine\/series\/\d+\/issues$/.test(path) && method === 'GET') {
    return recoveryResponse(state, path, method, body, () => ({
      status: 200,
      body: { comicvine_volume_id: 77001, series_name: SYNTHETIC_SERIES, issues: state.comicvineIssues },
    }))
  }
  if (path.endsWith('/v2/seriesMappings:preview') && method === 'POST') {
    const mappingPreview: RecoveryMappingPreview = state.mappingPreview ?? {
      preview_token: null,
      scope: { status: 'unavailable' },
      provider_series: null as never,
      counts: null as never,
      rows: [],
      issued_at: 0,
      expires_at: null,
    }
    return recoveryResponse(state, path, method, body, () => ({
      status: 200,
      body: mappingPreview,
    }))
  }
  ...
}
```

Oops — I wrote placeholder junk for mapping preview. Let me write the real content properly.

For seriesMappings:preview: original: `return recoveryResponse(state, path, method, body, () => ({ status: 200, body: state.mappingPreview ?? { preview_token: null, scope: { status: 'unavailable' } } }))` — TBody inferred as union of RecoveryMappingPreview | {preview_token: null, scope: {status: string}} → fine.

For series-mapping-commits POST:
```ts
if (path.endsWith('/v2/series-mapping-commits') && method === 'POST') {
  const requestedRows = body?.approved_row_ids ?? []
  const approvedRowIds = requestedRows
  state.seriesMappingCommits.push({ approvedRowIds })
  const payload = {
    idempotency_key: 'synthetic-mapping',
    confirmed_issue_ids: [9101],
    already_confirmed_issue_ids: [],
    needs_review_issue_ids: [9102],
    hydration_queued_issue_ids: [],
    series_mapping: { provider: 'comicvine', external_id: '77001', status: 'confirmed', evidence_source: 'reader' },
  }
  return recoveryResponse(state, path, method, body, () => ({ status: 200, body: payload }))
}
```
Note: `approvedRowIds` — original: `const requestedRows: unknown = (body as {...})?.approved_row_ids ?? []; const approvedRowIds = Array.isArray(requestedRows) ? requestedRows.filter((id: unknown): id is string => typeof id === 'string') : [];` → new: `const approvedRowIds = body?.approved_row_ids ?? []` (readonly string[]) ✓, push {approvedRowIds} ✓.

For duplicate detect GET: `return recoveryResponse(..., () => ({ status: 200, body: { groups: state.duplicateGroups } }))` — groups: RecoveryDuplicateGroup[] ✓.

For duplicate preview POST: 
```ts
const decisions = body?.decisions
const decided = decisions != null && Object.keys(decisions).length > 0
const payload = { ...state.duplicatePreview, can_apply: decided }
return recoveryResponse(..., () => ({ status: 200, body: payload }))
```
Hmm — `{ ...state.duplicatePreview, can_apply: decided }` — duplicatePreview is RecoveryDuplicatePreview (or null; state.dupplicatePreview is typed RecoveryDuplicatePreview | null, but inside this branch it should be set... TS: spread of possibly-null → `RecoveryDuplicatePreview | {}`? Actually spreading `T | null` gives... TS: `{...(state.duplicatePreview ?? {can_apply: false, ...})}` — messy. Original: `return { ...(state.duplicatePreview ?? {}), can_apply: decided }` where duplicatePreview: RecoveryDuplicatePreview | null → spreading null → TS allows spread of null? It compiled before (with unknown types). With typed state, `...(state.duplicatePreview ?? {})` spread of `RecoveryDuplicatePreview | {}`... TS may handle. To be safe: `const preview = state.duplicatePreview ?? { canonical_issue_id: 0, duplicate_issue_ids: [], canonical: ..., duplicates: [], actions: [], warnings: [], can_apply: false, preview_token: '' }` — ugh.

Simplest: `const base = state.duplicatePreview; const payload = base ? { ...base, can_apply: decided } : { canonical_issue_id: 0, ... }`. Hmm.

Actually spreading a union type in an object literal: TS allows spreading `T | null`? I believe object spread with null/undefined is allowed and ignored. `{ ...(x ?? {}) }` where x: RecoveryDuplicatePreview | null → TS computes spread type... It might error "Spread types may only be created from object types". RecoveryDuplicatePreview is object, {} is object → union spread OK? TS supports spreading unions I think. It compiled before with `RecoveryDuplicatePreview | null`? Before, duplicatePreview was `Record<string, unknown> | null` and it compiled → spread of union incl. null OK.

So: `const payload = { ...(state.duplicatePreview ?? {}), can_apply: decided }` should still compile (payload type: RecoveryDuplicatePreview-ish). TBody inference from closure ✓.

For duplicate apply/undo POST: mutate + payload.

OK. And installRecoveryJourneyApi:

```ts
export async function installRecoveryJourneyApi(page: Page, state: RecoveryJourneyState): Promise<void> {
  await page.route('**/api/**', (route) => route.continue())
  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const method = route.request().method()
    const body = method === 'POST' || method === 'PATCH' || method === 'PUT' ? jsonBody(route) : null
    const response = recoveryResponse(state, url.pathname, method, body, () => ({ status: 200, body: null as never }))
```
No — better:

```ts
    const response = recoveryResponse(state, url.pathname, method, body)
```
but recoveryResponse now requires `respond`. So:

```ts
    const response = await ownedResponse(state, url.pathname, method, body)
```
Let me restructure: recoveryResponse itself does the if-chain and returns via closures; the installer calls it. Since recoveryResponse is sync, installer:

```ts
    const response = recoveryResponse(state, url.pathname, method, body)
    if (response == null) return route.fallback()
    return route.fulfill({
      status: response.status,
      contentType: 'application/json',
      body: JSON.stringify(response.body),
    })
```
with recoveryResponse generic returning `RecoveryJourneyResponse<TBody> | null` where TBody is resolved per call via the closure arg. But TBody in recoveryResponse's signature: `respond: () => RecoveryJourneyResponse<TBody>` — the installer passes no closure! I need the installer to pass a closure. But the if-chain inside decides. Solution: pass a default? Or make recoveryResponse take the closure and the installer pass:

```ts
const response = recoveryResponse(state, url.pathname, method, body, () => null as RecoveryJourneyResponse<never>)
```
ugly.

Better: keep the if-chain inside recoveryResponse but have it RETURN the response object directly (not via closure) — the generic problem. Hmm.

Cleanest: make recoveryResponse take `respond` where the if-chain assigns to a variable:

```ts
export function recoveryResponse<TBody>(
  state: RecoveryJourneyState,
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
  respond: () => RecoveryJourneyResponse<TBody>,
): RecoveryJourneyResponse<TBody> | null {
  const owned = ... // can't easily
}
```

Alternative: change recoveryResponse to return the response via an out-param pattern... Simplest: have recoveryResponse NOT generic; instead have it return a *body* and let caller wrap? But state mutation...

Actually simplest: make recoveryResponse generic with a closure parameter, and at the call site in the installer, pass a closure that runs the chain? No.

Rethink: The chain is: given (state, path, method, body) → owned response or null. Write:

```ts
function ownedResponse<TBody>(
  state: RecoveryJourneyState,
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
  respond: () => RecoveryJourneyResponse<TBody>,
): RecoveryJourneyResponse<TBody> | null {
  if (...) { ... return ownedResponse(state, path, method, body, respond) }
  ...
}
```
The closure is only used for returning; recursion passes same respond. That works: `ownedResponse` returns via `respond()`. But then each branch: `return ownedResponse(state, path, method, body, respond, () => ({status: 200, body: {...}}))`? No — just `return ownedResponse(state, path, method, body, respond, ...)` hmm, the branch-specific payload differs, so:

```ts
if (cond) {
  ...
  return ownedResponse(state, path, method, body, () => ({ status: 200, body: { evaluator: 'enabled', threads } }))
}
```
where ownedResponse's signature: `(state, path, method, body, respond) => RecoveryJourneyResponse<TBody> | null` and it calls `respond()`? No — it must return the response: `return respond()`? But respond returns RecoveryJourneyResponse<TBody> which may be... For the terminal case it returns null. So:

```ts
export function recoveryResponse<TBody>(
  state: RecoveryJourneyState,
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
  respond: () => RecoveryJourneyResponse<TBody>,
): RecoveryJourneyResponse<TBody> | null {
  if (path.endsWith('/v2/reading-boundaries') && method === 'POST') {
    const threads: Record<number, RecoveryBoundary> = {}
    for (const threadId of requestedThreadIds(body)) threads[threadId] = state.boundaries[threadId] ?? availableBoundary(threadId)
    return respond(() => ({ status: 200, body: { evaluator: 'enabled', threads } }))
  }
  ...
  return null
}
```
Wait, respond takes no args and returns the response → `return respond(...)` can't pass args. Make respond accept the response: `respond: (response: RecoveryJourneyResponse<TBody>) => RecoveryJourneyResponse<TBody>`? Silly.

Simplest: make the branch return values flow: recoveryResponse returns `RecoveryJourneyResponse<TBody> | null` and each branch returns a full response object where TBody is pinned by... the problem is TBody can't be pinned per-branch in one generic function.

SOLUTION: Don't use generics. Use the loose-but-safe `RecoveryJourneyResponseBody` interface (all optional) for recoveryResponse's return, and for branches with payload shapes having extra fields, build the payload into a variable typed as the interface? Excess property check triggers on object literals assigned to a typed target — assigning a variable (not literal) avoids excess property checks! E.g.:

```ts
const payload: RecoveryJourneyResponseBody = { applied: true, graph: ..., removed: ..., status_after: ..., status_before: ... }
```
→ excess property check on fresh object literal → error. Damn.

So for those branches I need payload types that include those fields. I could add optional fields to RecoveryJourneyResponseBody:

```ts
export interface RecoveryJourneyResponseBody {
  readonly evaluator?: string
  readonly threads?: Record<number, RecoveryBoundary>
  readonly items?: RecoveryIssueCard[]
  readonly groups?: RecoveryDuplicateGroup[]
  readonly graph?: RecoveryGraph
  readonly commit?: RecoverySeriesMappingCommitResponse
  readonly reconciliation?: RecoveryDuplicatePreview
  readonly operation?: RecoveryBulkOperation
  readonly pool?: RecoveryRollPoolBody
  readonly applied?: boolean
  readonly removed?: string
  readonly status_after?: string
  readonly status_before?: string
}
```

Then all branch payloads fit (with optional extras). And handlers `return { status: 200, body: payload }` where payload: RecoveryJourneyResponseBody — but for branches like `{ evaluator, threads }` ✓; for graph: `{ status: 200, body: state.graph }` — state.graph is RecoveryGraph, assignable to optional RecoveryGraph ✓ (RecoveryGraph has status, cycles etc. — assignable to RecoveryJourneyResponseBody? RecoveryGraph has status: string, cycles... — RecoveryJourneyResponseBody has status?: string, graph?: RecoveryGraph... wait the field names differ: RecoveryGraph uses `status`, `cycles`, etc. — assigning RecoveryGraph to RecoveryJourneyResponseBody: RecoveryGraph has `status: string` but RecoveryJourneyResponseBody.status?: string ✓; but RecoveryGraph's `cycles` etc. are not in the response body → fine, structural assignability: target has all-optional props; source RecoveryGraph has extra props → extra props OK for non-literal assignment ✓. And source props must be compatible: target.graph?: RecoveryGraph — source has no `graph` prop → optional ✓.

OK so: recoveryResponse returns `RecoveryJourneyResponse<RecoveryJourneyResponseBody> | null`? Or just:

```ts
export interface RecoveryJourneyResponseBody { ...all fields... }
export interface RecoveryJourneyEnvelope { readonly status: number; readonly body: RecoveryJourneyResponseBody }
export function recoveryResponse(...): RecoveryJourneyEnvelope | null
```

Branch returns: `return { status: 200, body: { evaluator: 'enabled', threads } }` — body: {evaluator, threads} assignable to RecoveryJourneyResponseBody ✓ (both optional). Branch for graph: `body: state.graph` ✓. Branch for repairs: `body: { applied, graph, removed, status_after, status_before }` — all these are in RecoveryJourneyResponseBody (applied?, removed?, status_after?, status_before?) ✓ and graph?: RecoveryGraph ✓. 

Branch memberships: `body: {}` → assignable ✓ (empty object to all-optional).

Branch cards: `body: { items: [...] }` ✓ items?: RecoveryIssueCard[].

Branch series search: `body: { query, results, total_available, offset, limit, has_more }` → these are NOT in RecoveryJourneyResponseBody → excess property error! Ugh. Add: query?, results?, total_available?, offset?, limit?, has_more? Or just add a few generic optional fields. Simpler: add the needed optional fields as they arise. Let me just add a broad set of optional fields... but arbitrary optional fields with proper types.

Alternatively type `RecoveryJourneyResponseBody` more cleverly: make it:

```ts
export interface RecoveryJourneyResponseBody {
  readonly status?: string
  readonly evaluator?: string
  ...
}
```
No.

Honestly, the cleanest: make the envelope body type a union-free interface with all optional fields I need, adding as needed. Branches needing fields:

1. `{ evaluator: string; threads: Record<number, RecoveryBoundary> }` → evaluator, threads ✓
2. `{ items: RecoveryIssueCard[] }` → items ✓
3. `{}` → ✓
4. `state.graph` → graph ✓
5. `{applied, graph, removed, status_after, status_before}` → applied, removed, status_after, status_before, graph ✓
6. `{query, results, total_available, offset, limit, has_more}` → add query?, results?: RecoveryComicvineVolume[], total_available?, offset?, limit?, has_more? ✓
7. identity: `{issue_id, thread_id, thread_title, has_confirmed_identity, comicvine_issue_id, confirmed_mappings, candidate_mappings, has_unresolved}` → add these optional fields... comicvine_issue_id: string | null; confirmed_mappings: unknown[]; candidate_mappings: unknown[]; has_unresolved: boolean; issue_id: number; thread_id: number; thread_title: string; has_confirmed_identity: boolean.

This is ballooning. The union approach might actually be cleaner: define a union type of all response body shapes and use it. Let me define:

```ts
export type RecoveryJourneyResponseBody =
  | { evaluator: string; threads: Record<number, RecoveryBoundary> }
  | { items: RecoveryIssueCard[] }
  | { groups: RecoveryDuplicateGroup[] }
  | RecoveryGraph
  | { applied: boolean; graph: RecoveryGraph; removed: string; status_after: string; status_before: string }
  | { query: string; results: RecoveryComicvineVolume[]; total_available: number; offset: number; limit: number; has_more: boolean }
  | { issue_id: number; thread_id: number; thread_title: string; has_confirmed_identity: boolean; comicvine_issue_id: string | null; confirmed_mappings: unknown[]; candidate_mappings: unknown[]; has_unresolved: boolean }
  | { comicvine_volume_id: number; series_name: string; issues: RecoveryComicvineIssue[] }
  | { idempotency_key: string; confirmed_issue_ids: number[]; ... }
  | RecoveryMappingPreview
  | RecoveryDuplicatePreview
  | RecoveryBulkOperation
  | RecoveryRollPool...
```

Assignability to a union: each branch's literal must match one member. `{status:200, body: {evaluator, threads}}` → body matches member 1 ✓.

But is a union OK for lint? unsafe: union → checks members; all members are object types with concrete members → OK (no unknown). widening: return annotation is a union → classifyWideningTarget doesn't handle unions → returns null → OK.

And `RecoveryGraph` as a member: is RecoveryGraph (interface) OK? yes.

This is workable but I must be careful each branch's body matches exactly.

Given the enormous effort, maybe I should simplify by reducing response typing: use `RecoveryJourneyResponse<TBody>` generic with closure — I keep coming back. Let me just settle: **use the union type** for recoveryResponse's return and rollPool's return, with members as needed. Actually for rollPool, union:

```ts
export type RecoveryRollPoolResponseBody =
  | { die: number; default_die: number; ladder: number[]; last_roll: null; pool_reason: string }
  | { die: number; default_die: number; ladder: number[]; last_roll: null; pool_reason: string; thread_ids?: number[]; issue_ids?: number[]; rollable?: ... }
```
Getting messy with bootstrap.

STOP. New pragmatic approach for rollPool: type its return as generic-free union too? Or simply: give rollPoolResponse the loose typed body via all-optional interface including the needed fields:

```ts
export interface RecoveryRollPoolBody {
  readonly die?: number
  readonly default_die?: number
  readonly ladder?: number[]
  readonly last_roll?: unknown
  readonly pool_reason?: string
  readonly thread_ids?: number[]
  readonly issue_ids?: number[]
  readonly current_die?: number
  readonly manual_die?: number
  readonly rollable?: Array<{ thread: unknown; issue: unknown; routes: unknown[]; overflow_routes_count: number }>
}
```
Then branches assign fine (all optional, source has compatible props; source RecoveryGraph-like? no, sources are literals). Assignability of literal `{die: 6, default_die: 6, ladder: [...], last_roll: null}` to all-optional interface: OK (missing optional OK, no extra). Bootstrap body has `session_id` etc. → extra props on a literal → excess property error. Add those? bootstrap: session_id, user_id, current_die, manual_die, pending_thread_id, last_rolled_result, session_mode, active_thread, bandwidth, last_read, snoozed_threads, snoozed_count, rollable. If my interface includes current_die etc. but not session_id → excess error. Add a bunch? Ugly.

=> For rollPool use a generic-with-closure too, or just type rollPoolResponse's return as a union:

```ts
export type RecoveryRollPoolResponseBody =
  | { die: number; default_die: number; ladder: number[]; last_roll: null; pool_reason: string; thread_ids?: number[]; issue_ids?: number[]; rollable?: unknown }
  | { session_id: number; user_id: number; current_die: number; ... }
```
No.

**FINAL SIMPLIFICATION**: For rollPoolResponse, use a generic function with an inference-friendly structure: make it return the envelope via closures as well? The installer calls rollPoolResponse similarly.

Actually — simplest of all: type rollPoolResponse's return type as `RecoveryJourneyResponse<RecoveryRollPoolBody> | null` with the all-optional RecoveryRollPoolBody including all fields used across branches. The bootstrap branch body: `{session_id, user_id, current_die, manual_die, pending_thread_id, last_rolled_result, session_mode, active_thread, bandwidth, pool_reason, last_read, snoozed_threads, snoozed_count, rollable}` — I can include all these as optional fields in RecoveryRollPoolBody:

```ts
export interface RecoveryRollPoolBody {
  readonly die?: number
  readonly default_die?: number
  readonly ladder?: number[]
  readonly last_roll?: unknown
  readonly pool_reason?: string
  readonly thread_ids?: number[]
  readonly issue_ids?: number[]
  readonly current_die?: number
  readonly manual_die?: number
  readonly pending_thread_id?: number | null
  readonly last_rolled_result?: unknown
  readonly session_mode?: string
  readonly active_thread?: unknown
  readonly bandwidth?: unknown
  readonly last_read?: unknown
  readonly snoozed_threads?: number[]
  readonly snoozed_count?: number
  readonly rollable?: unknown
  readonly items?: RecoveryIssueCard[]
}
```
Then every branch body is assignable ✓ (all optional; branch bodies' props exist in the interface). Excess property check: source literals' props ⊆ interface props ✓ (die, default_die, ladder, last_roll, pool_reason ✓; thread_ids, issue_ids ✓; items ✓; bootstrap props ✓).

And `RecoveryJourneyResponse<RecoveryRollPoolBody>` — generic interface with TBody = RecoveryRollPoolBody → fine, or just define:

```ts
export interface RecoveryJourneyResponse<TBody> { readonly status: number; readonly body: TBody }
export function rollPoolResponse(...): RecoveryJourneyResponse<RecoveryRollPoolBody> | null { ... }
```
Return annotation `RecoveryJourneyResponse<RecoveryRollPoolBody> | null` → union with TSTypeReference → widening: classifyWideningTarget(union) → null → OK; unsafe: TSTypeReference RecoveryJourneyResponse → alias → type param TBody → resolved to RecoveryRollPoolBody → alias → ... eventually TSTypeLiteral? RecoveryRollPoolBody is an interface → for unsafe: `if (unwrapped.type !== 'TSTypeReference') return null; name; ... interfaceDeclarations = environment.interfaces.get(name); if (interfaceDeclarations !== undefined) return isEffectivelyEmptyInterface(...) ? 'empty-object' : null` → not empty → null → safe ✓.

Good. Similarly for recoveryResponse:

```ts
export interface RecoveryJourneyResponseBody { ...all optional fields... }
export interface RecoveryJourneyResponse { readonly status: number; readonly body: RecoveryJourneyResponseBody }
export function recoveryResponse(...): RecoveryJourneyResponse | null
```
with RecoveryJourneyResponseBody having all needed optional fields. Then branch returns `return { status: 200, body: {...} }` — the returned object literal must be assignable to RecoveryJourneyResponse: `{readonly status: number; readonly body: RecoveryJourneyResponseBody}` — readonly modifiers: returning a mutable literal to readonly target is fine ✓.

body: `{evaluator: 'enabled', threads}` assignable to RecoveryJourneyResponseBody (all optional, evaluator?: string ✓ threads?: Record<number, RecoveryBoundary> ✓) ✓.

body: `state.graph` → RecoveryGraph assignable to RecoveryJourneyResponseBody? Target props all optional; source RecoveryGraph has status: string ✓ (target.status?: string), cycles: RecoveryGraphCycle[] vs target.cycles? — I won't include cycles in the response body... but assignability: source has extra props — allowed for non-fresh types ✓; source prop types must be compatible only for shared props; missing target props OK since optional ✓. So RecoveryGraph assignable? Source `status: string` vs target `status?: string` ✓. Yes assignable.

body: `{applied, graph, removed, status_after, status_before}` → all present in response body as optional ✓ (applied?: boolean; graph?: RecoveryGraph; removed?: string; status_after?: string; status_before?: string) ✓.

body: `{query, results, total_available, offset, limit, has_more}` → need those optional fields in the response body → add: query?: string; results?: RecoveryComicvineVolume[]; total_available?: number; offset?: number; limit?: number; has_more?: boolean.

body: identity → add: issue_id?: number; thread_id?: number; thread_title?: string; has_confirmed_identity?: boolean; comicvine_issue_id?: string | null; confirmed_mappings?: unknown[]; candidate_mappings?: unknown[]; has_unresolved?: boolean.

body: series issues → add: comicvine_volume_id?: number; series_name?: string; issues?: RecoveryComicvineIssue[] ✓.

body: mapping preview → RecoveryMappingPreview assignable ✓ (source RecoveryMappingPreview → target optional RecoveryMappingPreview ✓).

body: commit → RecoverySeriesMappingCommitResponse ✓.

body: duplicate preview → RecoveryDuplicatePreview ✓.

body: duplicate groups → {groups: RecoveryDuplicateGroup[]} → add groups?: RecoveryDuplicateGroup[] ✓.

body: bulk op → {operation: RecoveryBulkOperation} → add operation?: RecoveryBulkOperation ✓.

body: repair preview `{applied: false, graph, removed, status_after, status_before}` ✓.

OK! Now I have a workable design. Let me write the final api file.

Also `RecoveryMappingPreview` etc. are defined in fixtures ✓ (I defined them). And `RecoveryComicvineVolume`, `RecoveryComicvineIssue` ✓. `RecoveryDuplicateGroup` ✓, `RecoveryDuplicatePreview` ✓, `RecoveryBulkOperation` ✓, `RecoverySeriesMappingCommitResponse` ✓, `RecoveryRollPoolBody` I'll define in api.

Let me write the file now, complete and consistent. I need to be careful with types:

- `state.comicvineVolume ?? {...}` → RecoveryComicvineVolume | {...} → for `results: [volume]` with results?: RecoveryComicvineVolume[] ✓.

- identity GET: `comicvine_issue_id: confirmed ? '88001' : null` → string | null ✓ (target optional string | null ✓).

- The `for` loop: `const threads: Record<number, RecoveryBoundary> = {}` — annotation Record<number, X>: widening? It's a variable with explicit annotation and init `{}` (empty) → skipped ✓; unsafe: value type RecoveryBoundary (interface) → safe ✓.

Hmm wait — actually, will `no-unsafe-dictionary-type` flag `Record<number, RecoveryBoundary>`? Value type is an interface → `unsafeDirectValue` for TSTypeReference RecoveryBoundary → not built-in, not transparent, not Record → alias lookup: is RecoveryBoundary a type alias? It's an interface → `visibleTypeAlias('RecoveryBoundary')` → probably null → then interfaceDeclarations → not empty → return null (safe) ✓.

OK writing now. Also need `RecoveryJourneyResponseBody` interface with all optional fields.

Let me write the complete file.</think>Now let me write the complete new `recoveryJourneyApi.ts`.<tool_call>write<arg_key>content</arg_key><arg_value>/**
 * Synthetic API routes for the issue #4657 recovery journeys (#6160).
 *
 * The recovery endpoints a journey reads are served from one bounded route per
 * installer: each handler owns its endpoints by request path and defers
 * everything else down the Playwright handler chain, so a journey's own stubs
 * and the real authenticated backend stay reachable. Every payload is
 * synthetic — no real title, issue id or account identifier exists here.
 */
import type { Page } from '@playwright/test'
import {
  availableBoundary,
  repairedGraph,
  requestedIds,
  requestedThreadIds,
  syntheticIssueCard,
  SYNTHETIC_SERIES,
  type RecoveryBoundary,
  type RecoveryComicvineIssue,
  type RecoveryComicvineVolume,
  type RecoveryDuplicateGroup,
  type RecoveryDuplicatePreview,
  type RecoveryIssueCard,
  type RecoveryJourneyRequestBody,
  type RecoveryJourneyState,
  type RecoveryMappingPreview,
  type RecoverySeriesMappingCommitResponse,
  type RecoveryBulkOperation,
  type RollFace,
} from './recoveryJourneyFixtures'

/** Synthetic Roll pool response body served by the fixture installers. */
export interface RecoveryRollPoolBody {
  readonly die?: number
  readonly default_die?: number
  readonly ladder?: number[]
  readonly last_roll?: unknown
  readonly pool_reason?: string
  readonly thread_ids?: number[]
  readonly issue_ids?: number[]
  readonly current_die?: number
  readonly manual_die?: number
  readonly pending_thread_id?: number | null
  readonly last_rolled_result?: unknown
  readonly session_mode?: string
  readonly active_thread?: unknown
  readonly bandwidth?: unknown
  readonly last_read?: unknown
  readonly snoozed_threads?: number[]
  readonly snoozed_count?: number
  readonly rollable?: unknown
  readonly items?: RecoveryIssueCard[]
}

/** Synthetic response envelope returned by one owned recovery endpoint. */
export interface RecoveryJourneyResponseBody {
  readonly evaluator?: string
  readonly threads?: Record<number, RecoveryBoundary>
  readonly items?: RecoveryIssueCard[]
  readonly groups?: RecoveryDuplicateGroup[]
  readonly graph?: import('./recoveryJourneyFixtures').RecoveryGraph
  readonly commit?: RecoverySeriesMappingCommitResponse
  readonly reconciliation?: RecoveryDuplicatePreview
  readonly operation?: RecoveryBulkOperation
  readonly pool?: RecoveryRollPoolBody
  readonly applied?: boolean
  readonly removed?: string
  readonly status_after?: string
  readonly status_before?: string
  readonly query?: string
  readonly results?: RecoveryComicvineVolume[]
  readonly total_available?: number
  readonly offset?: number
  readonly limit?: number
  readonly has_more?: boolean
  readonly issue_id?: number
  readonly thread_id?: number
  readonly thread_title?: string
  readonly has_confirmed_identity?: boolean
  readonly comicvine_issue_id?: string | null
  readonly confirmed_mappings?: unknown[]
  readonly candidate_mappings?: unknown[]
  readonly has_unresolved?: boolean
  readonly comicvine_volume_id?: number
  readonly series_name?: string
  readonly issues?: RecoveryComicvineIssue[]
}

/** One owned recovery or Roll response: status plus the synthetic body. */
export interface RecoveryJourneyResponse {
  readonly status: number
  readonly body: RecoveryJourneyResponseBody
}

/** Read a JSON request body; non-JSON bodies are not fixture candidates. */
function jsonBody(route: { request: () => { postDataJSON: () => unknown } }): RecoveryJourneyRequestBody | null {
  try {
    const parsed = route.request().postDataJSON() as RecoveryJourneyRequestBody | null
    // SAFETY: the synthetic recovery request contract keeps every field optional.
    return parsed ?? null
  } catch {
    return null
  }
}

export function recoveryResponse(
  state: RecoveryJourneyState,
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
): RecoveryJourneyResponse | null {
  if (path.endsWith('/v2/reading-boundaries') && method === 'POST') {
    const threads: Record<number, RecoveryBoundary> = {}
    for (const threadId of requestedThreadIds(body)) {
      threads[threadId] = state.boundaries[threadId] ?? availableBoundary(threadId)
    }
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: { evaluator: 'enabled', threads },
    }
    return response
  }
  if (path.endsWith('/v2/issues/cards') && method === 'POST') {
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: {
        items: requestedIds(body)
          .map((issueId) => state.cards[issueId])
          .filter((card): card is RecoveryIssueCard => card != null),
      },
    }
    return response
  }
  // The Queue resolves crossover memberships for its rows in one bounded batch.
  // A synthetic thread is not owned by the reader, so the real endpoint answers
  // 404 and the shared browser-health fixture would fail the journey on that
  // expected outcome; the synthetic batch reports no groups instead.
  if (path.endsWith('/v2/reading-order-groups:resolveMemberships') && method === 'POST') {
    const response: RecoveryJourneyResponse = { status: 200, body: {} }
    return response
  }
  if (path.endsWith('/v2/reading-graph') && method === 'GET') {
    const response: RecoveryJourneyResponse = { status: 200, body: state.graph }
    return response
  }
  if (path.endsWith('/v2/reading-graph/repairs') && method === 'POST') {
    const confirm = body?.confirm === true
    if (!confirm) {
      state.repairPreviews += 1
      const response: RecoveryJourneyResponse = {
        status: 200,
        body: {
          applied: false,
          graph: state.graph,
          removed: 'Preview: the stored ordering rule would be removed. Nothing is saved yet.',
          status_after: 'ok',
          status_before: state.graph.status ?? 'cycle',
        },
      }
      return response
    }
    state.repairApplies += 1
    state.graph = repairedGraph()
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: {
        applied: true,
        graph: state.graph,
        removed: 'Removed the stored ordering rule that formed the cycle.',
        status_after: 'ok',
        status_before: 'cycle',
      },
    }
    return response
  }
  if (path.endsWith('/v2/comicvine/search/series') && method === 'GET') {
    const volume = state.comicvineVolume ?? {
      comicvine_volume_id: 77001,
      name: SYNTHETIC_SERIES,
      publisher: 'Synthetic Press',
      start_year: 2024,
      issue_count: 2,
      site_detail_url: null,
      image: null,
    }
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: { query: 'synthetic', results: [volume], total_available: 1, offset: 0, limit: 20, has_more: false },
    }
    return response
  }
  const identityMatch = /\/v2\/comicvine\/issues\/(\d+)\/identity(:confirm)?$/.exec(path)
  if (identityMatch && method === 'GET') {
    const confirmed = state.identityConfirmations > 0
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: {
        issue_id: Number(identityMatch[1]),
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: confirmed,
        comicvine_issue_id: confirmed ? '88001' : null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }
    return response
  }
  if (identityMatch?.[2] != null && method === 'POST') {
    state.identityConfirmations += 1
    // A committed confirmation also updates the batched card projection, the
    // same way the real recovery invalidation refreshes every surface.
    const confirmedIssueId = Number(identityMatch[1])
    const confirmedCard = state.cards[confirmedIssueId]
    if (confirmedCard) {
      state.cards[confirmedIssueId] = {
        ...confirmedCard,
        mapping_state: 'confirmed',
        has_confirmed_identity: true,
        comicvine_issue_id: 88001,
        provider_issue_number: String(confirmedCard.issue_number),
      }
    }
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: {
        issue_id: confirmedIssueId,
        thread_id: 0,
        thread_title: SYNTHETIC_SERIES,
        has_confirmed_identity: true,
        comicvine_issue_id: '88001',
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }
    return response
  }
  if (/\/v2\/comicvine\/series\/\d+\/issues$/.test(path) && method === 'GET') {
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: { comicvine_volume_id: 77001, series_name: SYNTHETIC_SERIES, issues: state.comicvineIssues },
    }
    return response
  }
  if (path.endsWith('/v2/seriesMappings:preview') && method === 'POST') {
    const mappingPreview = state.mappingPreview
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: mappingPreview ?? { preview_token: null, scope: { status: 'unavailable' } },
    }
    return response
  }
  if (path.endsWith('/v2/series-mapping-commits') && method === 'POST') {
    const approvedRowIds = body?.approved_row_ids ?? []
    state.seriesMappingCommits.push({ approvedRowIds })
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: {
        idempotency_key: 'synthetic-mapping',
        confirmed_issue_ids: [9101],
        already_confirmed_issue_ids: [],
        needs_review_issue_ids: [9102],
        hydration_queued_issue_ids: [],
        series_mapping: {
          provider: 'comicvine',
          external_id: '77001',
          status: 'confirmed',
          evidence_source: 'reader',
        },
      },
    }
    return response
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/detect') && method === 'GET') {
    const response: RecoveryJourneyResponse = { status: 200, body: { groups: state.duplicateGroups } }
    return response
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/preview') && method === 'POST') {
    const decisions = body?.decisions
    const decided = decisions != null && Object.keys(decisions).length > 0
    const preview = state.duplicatePreview
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: preview ? { ...preview, can_apply: decided } : { canonical_issue_id: 0, can_apply: decided },
    }
    return response
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/apply') && method === 'POST') {
    state.duplicateApplies += 1
    const response: RecoveryJourneyResponse = {
      status: 200,
      body: { reconciliation_id: 4242, undo_snapshot_id: 777, merged_issue_ids: [] },
    }
    return response
  }
  if (path.endsWith('/v2/issue-duplicate-reconciliation/undo') && method === 'POST') {
    state.duplicateUndos += 1
    const response: RecoveryJourneyResponse = { status: 200, body: {} }
    return response
  }
  const operationMatch = /\/v2\/issue-read-operations\/(\d+)(\/undo)?$/.exec(path)
  if (operationMatch) {
    const operationId = Number(operationMatch[1])
    const entry = state.bulkOperations.find((candidate) => Number(candidate.operation.id) === operationId)
    if (operationMatch[2] != null && method === 'POST') {
      state.bulkUndos += 1
      if (entry) entry.operation.undone_at = new Date().toISOString()
      const response: RecoveryJourneyResponse = {
        status: 200,
        body: { operation: entry?.operation ?? { id: operationId }, undone_issue_ids: [], skipped_issue_ids: [] },
      }
      return response
    }
    if (!entry) return null
    const response: RecoveryJourneyResponse = { status: 200, body: entry.operation }
    return response
  }
  return null
}

export async function installRecoveryJourneyApi(page: Page, state: RecoveryJourneyState): Promise<void> {
  // Terminal handler first so the dispatcher below stays first in the chain:
  // anything no fixture owns still reaches the real authenticated backend.
  await page.route('**/api/**', (route) => route.continue())
  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const method = route.request().method()
    const body = method === 'POST' || method === 'PATCH' || method === 'PUT' ? jsonBody(route) : null
    const response = recoveryResponse(state, url.pathname, method, body)
    if (response == null) return route.fallback()
    return route.fulfill({
      status: response.status,
      contentType: 'application/json',
      body: JSON.stringify(response.body),
    })
  })
}

export function rollPoolResponse(
  faces: readonly RollFace[],
  path: string,
  method: string,
  body: RecoveryJourneyRequestBody | null,
): RecoveryJourneyResponse<RecoveryRollPoolBody> | null {
  if (path.endsWith('/v2/roll/die-state') && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryRollPoolBody> = {
      status: 200,
      body: { die: 6, default_die: 6, ladder: [2, 4, 6, 8, 10, 12, 20], last_roll: null },
    }
    return response
  }
  if (path.endsWith('/v2/roll/eligible-issue-ids') && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryRollPoolBody> = {
      status: 200,
      body: {
        die: 6,
        thread_ids: faces.map((face) => face.threadId),
        issue_ids: faces.map((face) => face.issueId),
        pool_reason: faces.length > 0 ? 'ready' : 'empty',
      },
    }
    return response
  }
  if (path.endsWith('/v2/issues/cards') && method === 'POST') {
    const response: RecoveryJourneyResponse<RecoveryRollPoolBody> = {
      status: 200,
      body: {
        items: requestedIds(body)
          .map((issueId) => faces.find((face) => face.issueId === issueId))
          .filter((face): face is RollFace => face != null)
          .map((face) => syntheticIssueCard({ issueId: face.issueId, threadId: face.threadId, threadTitle: face.threadTitle, issueNumber: face.issueNumber })),
      },
    }
    return response
  }
  if (path.endsWith('/v2/roll/bootstrap') && method === 'GET') {
    const response: RecoveryJourneyResponse<RecoveryRollPoolBody> = {
      status: 200,
      body: {
        die: 6,
        default_die: 6,
        pool_reason: faces.length > 0 ? 'ready' : 'empty',
        rollable: faces.map((face, index) => ({
          thread: {
            id: face.threadId,
            title: face.threadTitle,
            issues_remaining: 1,
            queue_position: index + 1,
            issue_id: face.issueId,
            issue_number: face.issueNumber,
            next_issue_id: face.issueId,
            next_issue_number: face.issueNumber,
            total_issues: 1,
            reading_progress: null,
            tags: [],
          },
          issue: { id: face.issueId, number: face.issueNumber },
          routes: [],
          overflow_routes_count: 0,
        })),
      },
    }
    return response
  }
  return null
}

/**
 * Bind the Roll resources one eligibility assertion reads.
 *
 * The pool is served from the given faces so the reader is proven to land back
 * on Roll with exactly the comics the recovery action made (or kept) eligible.
 */
export async function installSyntheticRollPool(page: Page, faces: readonly RollFace[]): Promise<void> {
  await page.route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const method = route.request().method()
    const body = method === 'POST' ? jsonBody(route) : null
    const response = rollPoolResponse(faces, url.pathname, method, body)
    if (response == null) return route.fallback()
    return route.fulfill({
      status: response.status,
      contentType: 'application/json',
      body: JSON.stringify(response.body),
    })
  })
}
