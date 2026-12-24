import { useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { useCreatorComparison } from '../hooks/useCreatorComparison'
import { getApiErrorStatus } from '../utils/apiError'
import { parseCreatorKey } from '../utils/creatorKey'
import { SMALL_SAMPLE_THRESHOLD } from '../utils/creatorUtils'
import { CreatorMetricDrilldownModal } from '../components/CreatorMetricDrilldownModal'
import Breadcrumbs from '../components/Breadcrumbs'
import GlossaryLink from '../components/GlossaryLink'
import ComparisonCard from './creators/ComparisonCard'
import ComparisonMatrix from './creators/ComparisonMatrix'
import {
  comparisonGridClasses,
  MetricClickContext,
  type MetricClickParams,
} from './creators/ComparisonMetrics'

interface ActiveMetric {
  isOpen: boolean
  creatorKey: string
  metricType: string
  metricLabel: string
  initialParams?: MetricClickParams
}

export default function CreatorComparisonPage() {
  const [searchParams] = useSearchParams()
  const keysParam = searchParams.get('keys')
  // Trim each key before validation so a deep link like
  // `?keys=creator:7,%20creator:12` loads instead of being rejected (#3462).
  const keys = keysParam ? keysParam.split(',').map((key: string) => key.trim()).filter(Boolean) : []
  const uniqueKeys = Array.from(new Set(keys))
  const creatorsReturnUrl =
    uniqueKeys.length > 0 ? `/creators?keys=${encodeURIComponent(uniqueKeys.join(','))}` : '/creators'

  const { data, isPending, isError, error } = useCreatorComparison(uniqueKeys.length > 0 ? uniqueKeys : null)

  // Metric evidence view (#3460): each card's metric control opens the issues
  // behind the value, scoped to the creator that rendered it.
  const [activeModal, setActiveModal] = useState<ActiveMetric>({
    isOpen: false,
    creatorKey: '',
    metricType: '',
    metricLabel: '',
  })

  const handleMetricClick = (
    creatorKey: string,
    metricType: string,
    metricLabel: string,
    params?: MetricClickParams,
  ) => {
    setActiveModal({ isOpen: true, creatorKey, metricType, metricLabel, initialParams: params })
  }

  const invalidSyntax = uniqueKeys.some((key: string) => parseCreatorKey(key.trim()) === null)
  const inputInvalid = uniqueKeys.length < 2 || uniqueKeys.length > 4 || invalidSyntax

  if (inputInvalid) {
    // A count problem states the accepted input explicitly; malformed syntax
    // keeps its own explanation. Both name the Creators page (#3462).
    const countExplanation = uniqueKeys.length > 4
      ? 'Comparison accepts 2 to 4 creator keys (format creator:<id>, separated by commas). Select 2 to 4 creators from the Creators page to compare them.'
      : uniqueKeys.length < 2
        ? 'Comparison requires 2 to 4 creator keys (format creator:<id>, separated by commas). Select 2 to 4 creators from the Creators page to compare them.'
        : null
    const syntaxExplanation = invalidSyntax
      ? 'Invalid creator key format: expected creator:<external-person-id> (stable ComicVine person id, no display names).'
      : null
    return (
      <div className="cover-wall-backing mx-auto w-full max-w-5xl px-4 py-4 md:px-6">
        <Breadcrumbs items={[{ label: 'Creators', to: creatorsReturnUrl }, { label: 'Compare' }]} />
        <h1 className="mt-1 text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
          Creator Comparison
        </h1>
        <div className="mt-4">
          <p className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
            {countExplanation ?? syntaxExplanation ?? (
              <>
                Select 2 to 4 creators from the{' '}
                <Link to={creatorsReturnUrl} className="underline">
                  Creators page
                </Link>{' '}
                to compare them.
              </>
            )}
          </p>
          <div className="mt-2 flex flex-wrap gap-2">
            <Link
              to={creatorsReturnUrl}
              className="rounded-lg text-sm font-bold underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              style={{ color: 'var(--theme-text-muted)' }}
            >
              Back to Creators
            </Link>
            {uniqueKeys.length > 0 && (
              <Link
                to={creatorsReturnUrl}
                className="min-h-10 rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
              >
                Change selection
              </Link>
            )}
          </div>
        </div>
      </div>
    )
  }

  if (isPending) {
    return (
      <div className="cover-wall-backing mx-auto w-full max-w-5xl px-4 py-4 md:px-6" aria-label="Loading creator comparison">
        <Breadcrumbs items={[{ label: 'Creators', to: creatorsReturnUrl }, { label: 'Compare' }]} />
        <h1 className="mt-1 text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
          Creator Comparison
        </h1>
        <div className={`mt-6 grid gap-6 ${comparisonGridClasses(uniqueKeys.length)}`}>
          {[0, 1, 2, 3].slice(0, uniqueKeys.length).map((index) => (
            <div key={index} className="h-72 animate-pulse rounded-2xl" style={{ backgroundColor: 'var(--theme-bg-panel)' }} />
          ))}
        </div>
      </div>
    )
  }

  if (isError || !data) {
    const notFound = getApiErrorStatus(error) === 404
    return (
      <div className="cover-wall-backing mx-auto w-full max-w-5xl px-4 py-4 md:px-6">
        <Breadcrumbs items={[{ label: 'Creators', to: creatorsReturnUrl }, { label: 'Compare' }]} />
        <h1 className="mt-1 text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
          {notFound ? 'Creators not found' : 'Could not load comparison'}
        </h1>
        <p className="mt-2 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
          {notFound
            ? 'One or more creators are not in your library.'
            : 'The comparison failed to load. Your data is unchanged.'}
        </p>
        {!notFound && (
          <button
            type="button"
            onClick={() => window.location.reload()}
            className="mt-4 min-h-11 rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
          >
            Try again
          </button>
        )}
        <div className="mt-2 flex flex-wrap gap-2">
          <Link
            to={creatorsReturnUrl}
            className="rounded-lg text-sm font-bold underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            style={{ color: 'var(--theme-text-muted)' }}
          >
            Back to Creators
          </Link>
          {uniqueKeys.length > 0 && (
            <Link
              to={creatorsReturnUrl}
              className="min-h-10 rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
            >
              Change selection
            </Link>
          )}
        </div>
      </div>
    )
  }

  const comparisonItems = Object.values(data.comparisons)
  const hasSmallSample = data.insufficient_data_keys.some(
    (key) => data.comparisons[key] !== undefined,
  )
  const resolvedKeys = new Set(Object.keys(data.comparisons))
  const missingKeys = uniqueKeys.filter((key: string) => !resolvedKeys.has(key))
  const hasMixedResult = missingKeys.length > 0 && comparisonItems.length > 0
  const resolvedReturnUrl =
    resolvedKeys.size > 0
      ? `/creators?keys=${encodeURIComponent(Array.from(resolvedKeys).join(','))}`
      : creatorsReturnUrl

  return (
    <div className="cover-wall-backing mx-auto w-full max-w-5xl px-4 py-4 md:px-6">
      <Breadcrumbs items={[{ label: 'Creators', to: resolvedReturnUrl }, { label: 'Compare' }]} />
      <header className="mt-4 flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
            Creator Comparison
          </h1>
          <p className="mt-1 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
            Compare your own ratings and reading patterns, side by side.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <p className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
            Comparing {comparisonItems.length} creator{comparisonItems.length === 1 ? '' : 's'}
          </p>
          {comparisonItems.length > 0 && (
            <Link
              to={resolvedReturnUrl}
              className="min-h-10 rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
            >
              Change selection
            </Link>
          )}
        </div>
      </header>

      {hasMixedResult && (
        <div
          className="mt-4 rounded-xl border px-4 py-3"
          style={{
            borderColor: 'var(--theme-warning)',
            backgroundColor: 'color-mix(in srgb, var(--theme-warning) 10%, transparent)',
          }}
          role="alert"
        >
          <p className="text-sm" style={{ color: 'var(--theme-text-primary)' }}>
            <strong>Note:</strong> One or more requested creators could not be included in this comparison.
            The comparison reflects only the creators available in your library.
          </p>
          <p className="mt-1 text-sm" style={{ color: 'var(--theme-text-primary)' }}>
            Unknown or unavailable creator keys: {missingKeys.join(', ')}.
          </p>
        </div>
      )}

      {hasSmallSample && (
        <div
          className="mt-4 rounded-xl border px-4 py-3"
          style={{
            borderColor: 'var(--theme-warning)',
            backgroundColor: 'color-mix(in srgb, var(--theme-warning) 10%, transparent)',
          }}
        >
          <p className="text-sm" style={{ color: 'var(--theme-text-primary)' }}>
            <strong>Small sample:</strong> fewer than {SMALL_SAMPLE_THRESHOLD} rated comics
            (distinct comics you have rated). Average ratings based on a small sample may be
            less representative.{' '}
            <GlossaryLink id="small-sample">Glossary</GlossaryLink>
          </p>
        </div>
      )}

      {data.coverage && (!data.coverage.ratings_complete || !data.coverage.read_unrated_complete || !data.coverage.upcoming_complete) && (
        <div className="mt-2" role="note">
          <p className="text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            Creator info is incomplete: {data.coverage.rated_issues_with_creator_metadata} of{' '}
            {data.coverage.rated_issues_total} rated issues,{' '}
            {data.coverage.read_unrated_issues_with_creator_metadata} of{' '}
            {data.coverage.read_unrated_issues_total} read issues with no stored rating, and{' '}
            {data.coverage.unread_issues_with_creator_metadata} of{' '}
            {data.coverage.unread_issues_total} unread issues have creator info.
            The real counts may be higher.
          </p>
          <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
            Issues without creator info cannot be counted toward any creator, so a
            creator&apos;s totals may be incomplete rather than proof of less work.
          </p>
        </div>
      )}

      <ComparisonMatrix items={comparisonItems} />

      <div className={`mt-6 grid gap-6 ${comparisonGridClasses(comparisonItems.length)}`}>
        {comparisonItems.map((item) => (
          <MetricClickContext.Provider
            key={item.canonical_creator_key}
            value={(metricType, metricLabel, params) =>
              handleMetricClick(item.canonical_creator_key, metricType, metricLabel, params)
            }
          >
            <ComparisonCard item={item} />
          </MetricClickContext.Provider>
        ))}
      </div>

      {comparisonItems.length === 0 && (
        <div className="mt-6">
          <p className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
            None of the selected creators are available in your library — the comparison can
            only include creators with issues credited to them in your library.
          </p>
          {missingKeys.length > 0 && (
            <p className="mt-1 text-sm" style={{ color: 'var(--theme-text-primary)' }}>
              Unknown or unavailable creator keys: {missingKeys.join(', ')}.
            </p>
          )}
          <div className="mt-2 flex flex-wrap gap-2">
            <Link
              to={resolvedReturnUrl}
              className="rounded-lg text-sm font-bold underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              style={{ color: 'var(--theme-text-muted)' }}
            >
              Back to Creators
            </Link>
            {keys.length > 0 && (
              <Link
                to={resolvedReturnUrl}
                className="min-h-10 rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
              >
                Change selection
              </Link>
            )}
          </div>
        </div>
      )}

      <CreatorMetricDrilldownModal
        isOpen={activeModal.isOpen}
        onClose={() => setActiveModal((prev) => ({ ...prev, isOpen: false }))}
        creatorKey={activeModal.creatorKey}
        metricType={activeModal.metricType}
        metricLabel={activeModal.metricLabel}
        initialParams={activeModal.initialParams}
      />
    </div>
  )
}
