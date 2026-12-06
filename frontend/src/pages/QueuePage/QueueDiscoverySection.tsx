import LibrarySearchPanel from '../../components/LibrarySearchPanel'

/**
 * Read-only discovery section for the Queue page (#5959).
 *
 * Composes the library search panel focused on queued series. Discovery
 * filters are read-only: they never change Roll eligibility, and the panel
 * owns its bounded server-side search and facet queries.
 */
export default function QueueDiscoverySection() {
  return <LibrarySearchPanel initialScope="queue" />
}
