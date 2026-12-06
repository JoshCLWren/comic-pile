import type { components } from './generated/openapi'

export * from './types/index'

/**
 * Authenticated user payload generated from the FastAPI OpenAPI contract.
 *
 * Keep the public types barrel on the generated response so backend changes to
 * UserResponse produce a deterministic frontend type diff instead of silently
 * drifting from a handwritten copy.
 */
export type AuthUser = components['schemas']['UserResponse']

/**
 * Authentication token payload generated from the FastAPI OpenAPI contract.
 *
 * Keep the public types barrel on the generated response so backend changes to
 * TokenResponse produce a deterministic frontend type diff instead of silently
 * drifting from a handwritten copy.
 */
export type AuthTokens = components['schemas']['TokenResponse']

/**
 * Core contracts whose generated OpenAPI shapes already match the existing
 * frontend call sites. Keep incompatible ergonomic types handwritten until the
 * backend schema and frontend contract can be migrated together deliberately.
 */
export type ThreadUpdatePayload = components['schemas']['ThreadUpdate']
/** AIP-134 partial update body for `PATCH /api/v2/threads/{thread_id}`. */
export type ThreadPatchPayload = import('./types/index').ThreadPatchPayload
export type ReactivateThreadPayload = components['schemas']['ReactivateRequest']
export type Dependency = components['schemas']['DependencyResponse']
export type ThreadDependenciesResponse = components['schemas']['ThreadDependenciesResponse']
export type IssueDependencyEdge = components['schemas']['IssueDependencyEdge']
export type IssueDependenciesResponse = components['schemas']['IssueDependenciesResponse']
export type BugReportCreate = components['schemas']['BugReportCreate']
export type BugReportResponse = components['schemas']['BugReportResponse']
export type BugReportV2Response = components['schemas']['BugReportV2Response']
