import { useCreatorShowcase } from '../hooks'
import ImageWithLoading from '../components/ImageWithLoading'
import { coverUrlForDisplay, type CoverDisplaySize } from '../utils/coverImageSource'

export default function CreatorsShowcasePage() {
  const { data, isPending, isError, refetch } = useCreatorShowcase()

  if (isPending) {
    return (
      <div className="mx-auto w-full max-w-5xl px-4 md:px-6 py-12">
        <div className="text-center" role="status" aria-live="polite">
          <p className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
            Loading creator showcase…
          </p>
        </div>
      </div>
    )
  }

  if (isError) {
    return (
      <div className="mx-auto w-full max-w-5xl px-4 md:px-6 py-12">
        <div className="text-center space-y-4">
          <p className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
            Could not load creator showcase.
          </p>
          <button
            type="button"
            onClick={() => refetch()}
            className="px-4 py-2 bg-[var(--theme-comic-accent)]/20 border border-[var(--theme-comic-accent)]/50 rounded-lg text-xs font-semibold text-[var(--theme-comic-accent)] hover:bg-[var(--theme-comic-accent)]/30 transition-colors"
          >
            Retry
          </button>
        </div>
      </div>
    )
  }

  const scenes = data?.scenes ?? []
  const fallbackIssues = data?.fallback?.issues ?? []

  if (scenes.length === 0 && fallbackIssues.length === 0) {
    return (
      <div className="mx-auto w-full max-w-5xl px-4 md:px-6 py-12">
        <div className="text-center space-y-4">
          <h1 className="text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
            Creator Showcase
          </h1>
          <p className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
            No rated creators yet. Rating an issue adds its creators here.
          </p>
        </div>
      </div>
    )
  }

  return (
    <div className="mx-auto w-full max-w-5xl px-4 md:px-6">
      <h1 className="text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
        Creator Showcase
      </h1>
      <p className="mt-1 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
        Your top creators and their highest-rated issues.
      </p>

      {scenes.map((scene, sceneIndex) => (
        <CreatorSceneSection key={scene.canonical_creator_key} scene={scene} rank={sceneIndex + 1} />
      ))}

      {fallbackIssues.length > 0 && (
        <FallbackSection issues={fallbackIssues} />
      )}
    </div>
  )
}

function CreatorSceneSection({
  scene,
  rank,
}: {
  scene: {
    canonical_creator_key: string
    display_name: string
    average_rating: number | null
    ratings_count: number
    coverage: { ratings_complete: boolean }
    issues: Array<{
      issue_id: number
      issue_number: string
      thread_id: number
      thread_title: string
      effective_rating?: number | null
      cover_url?: string | null
    }>
  }
  rank: number
}) {
  return (
    <section className="mt-8" aria-labelledby={`scene-${scene.canonical_creator_key}-heading`}>
      <div className="flex flex-wrap items-center justify-between gap-2 mb-4">
        <h2
          id={`scene-${scene.canonical_creator_key}-heading`}
          className="text-lg font-bold"
          style={{ color: 'var(--theme-text-primary)' }}
        >
          #{rank} {scene.display_name}
        </h2>
        <div className="flex flex-wrap items-center gap-3 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
          <span>
            {scene.average_rating != null ? `${scene.average_rating.toFixed(1)}★` : 'Unrated'}
          </span>
          <span>·</span>
          <span>{scene.ratings_count} rated issue{scene.ratings_count !== 1 ? 's' : ''}</span>
          {!scene.coverage.ratings_complete && (
            <>
              <span>·</span>
              <span className="text-[var(--theme-warning)]">Partial coverage</span>
            </>
          )}
        </div>
      </div>

      <div className="grid grid-cols-2 md:grid-cols-3 lg:grid-cols-6 gap-3">
        {scene.issues.map((issue) => (
          <ShowcaseIssueCard key={issue.issue_id} issue={issue} />
        ))}
      </div>
    </section>
  )
}

function FallbackSection({
  issues,
}: {
  issues: Array<{
    issue_id: number
    issue_number: string
    thread_id: number
    thread_title: string
    effective_rating?: number | null
    cover_url?: string | null
  }>
}) {
  return (
    <section className="mt-8" aria-labelledby="fallback-heading">
      <h2
        id="fallback-heading"
        className="text-lg font-bold"
        style={{ color: 'var(--theme-text-primary)' }}
      >
        More from your library
      </h2>
      <div className="grid grid-cols-2 md:grid-cols-3 lg:grid-cols-6 gap-3 mt-4">
        {issues.map((issue) => (
          <ShowcaseIssueCard key={issue.issue_id} issue={issue} />
        ))}
      </div>
    </section>
  )
}

function ShowcaseIssueCard({
  issue,
}: {
  issue: {
    issue_id: number
    issue_number: string
    thread_id: number
    thread_title: string
    effective_rating?: number | null
    cover_url?: string | null
  }
}) {
  const coverUrl = coverUrlForDisplay(issue.cover_url ?? undefined, 'compact')

  return (
    <article className="group relative rounded-xl overflow-hidden bg-[var(--theme-bg-surface)] border" style={{ borderColor: 'var(--theme-border)' }}>
      <div className="aspect-[2/3] relative overflow-hidden">
        {coverUrl ? (
          <ImageWithLoading
            src={coverUrl}
            alt=""
            loading="lazy"
            className="w-full h-full object-cover transition-transform duration-200 group-hover:scale-105"
          />
        ) : (
          <div className="w-full h-full flex items-center justify-center" style={{ backgroundColor: 'var(--theme-bg-page)' }}>
            <span className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>No cover</span>
          </div>
        )}
        {issue.effective_rating != null && (
          <div className="absolute top-2 right-2 px-1.5 py-0.5 rounded text-xs font-semibold bg-black/70 text-white">
            {issue.effective_rating.toFixed(1)}★
          </div>
        )}
      </div>
      <div className="p-3 space-y-1">
        <h3 className="text-sm font-semibold truncate group-hover:underline" style={{ color: 'var(--theme-text-primary)' }}>
          {issue.thread_title}
        </h3>
        <p className="text-xs truncate" style={{ color: 'var(--theme-text-muted)' }}>
          #{issue.issue_number}
        </p>
      </div>
    </article>
  )
}