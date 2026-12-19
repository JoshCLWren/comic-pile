/* Dependency, blocking and flowchart types (#7424). */

import type { components } from '../generated/openapi'

export type BlockingDependency = components['schemas']['BlockingDependency']

export type BlockingInfoResponse = components['schemas']['BlockingExplanation']

export type BatchBlockingInfoResponse = components['schemas']['BatchBlockingExplanationResponse']

export interface DependencyCreatePayload {
  sourceType?: 'thread' | 'issue';
  sourceId: number;
  targetType?: 'thread' | 'issue';
  targetId: number;
}

export type Dependency = components['schemas']['DependencyResponse']

export type ThreadDependenciesResponse = components['schemas']['ThreadDependenciesResponse']

export type ConnectedThreadInfo = components['schemas']['ConnectedThreadInfo']

export type ConnectedDependenciesResponse = components['schemas']['ThreadConnectedResponse']

export type IssueDependencyEdge = components['schemas']['IssueDependencyEdge']

export type IssueDependenciesResponse = components['schemas']['IssueDependenciesResponse']

export type ThreadIssueDependenciesResponse = components['schemas']['ThreadIssueDependenciesResponse']

/**
 * A positioned node for the dependency flowchart
 */
export interface FlowchartNode {
  /** Thread ID (or negative issue ID for issue nodes) */
  id: number;
  /** Thread or issue title */
  title: string;
  /** X position */
  x: number;
  /** Y position */
  y: number;
  /** Whether this thread is blocked */
  isBlocked: boolean;
  /** True for issue-level nodes (smaller, different style) */
  isIssueNode?: boolean;
  /** Which thread this issue belongs to (only for issue nodes) */
  parentThreadId?: number;
}

/**
 * An edge between two nodes in the dependency flowchart
 */
export interface FlowchartEdge {
  /** Unique edge identifier */
  id: string;
  /** Source node ID */
  sourceId: number;
  /** Target node ID */
  targetId: number;
  /** SVG path data */
  path: string;
  /** Whether this edge represents a blocking relationship */
  isBlocking: boolean;
  /** Whether this edge was synthesized from issue-level dependencies */
  isIssueLevel?: boolean;
}

/**
 * Dependency shape used by the flowchart layout engine.
 * Thread-level deps use this directly; issue-level deps are converted to this
 * form with negative IDs to distinguish from thread IDs.
 */
export interface FlowchartDependency {
  id: number | string;
  source_id: number;
  target_id: number;
  /** True when this edge was synthesized from issue-level dependencies */
  is_issue_level?: boolean;
  /** Parent thread ID for issue-level source (set when source_id is negative) */
  source_parent_thread_id?: number;
  /** Parent thread ID for issue-level target (set when target_id is negative) */
  target_parent_thread_id?: number;
  created_at: string;
}

/**
 * Result of laying out a dependency graph
 */
export interface GraphLayout {
  /** Positioned nodes */
  nodes: FlowchartNode[];
  /** Edges with computed paths */
  edges: FlowchartEdge[];
  /** Total width of the layout */
  width: number;
  /** Total height of the layout */
  height: number;
}
