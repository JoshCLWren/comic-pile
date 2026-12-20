# ComicPile Public SEO Surface

This document is the durable, code-level contract for ComicPile's crawlable public surface
(epic #3064). It records which routes are indexable, where the policy lives, how it is
regression-tested, and which launch chores are intentionally manual.

## Indexability policy

Exactly one route is a search crawl target: the public landing page at `/`. Every other
route is either a public utility page that must not appear in search results, or an
authenticated route that must never be crawled or indexed.

| Visibility | Meaning | Routes |
|---|---|---|
| `public-indexable` | Crawlable public surface; one stable canonical URL. | `/` |
| `public-noindex` | Public utility or redirect source; never indexed. | `/login`, `/register`, `/forgot-password`, `/reset-password`, `/demo`, `/rate`, `/analytics`, `/roll`, `/help`, `/threads/:id` |
| `private` | Authenticated routes; never crawl targets. | Everything else, including `/queue`, `/thread/:id`, `/creators*`, `/history`, `/crossovers*`, `/continuity-plans*`, `/cbl-sources`, `/whats-new`, `/glossary` |

Unknown paths default to `private`, so a newly added route can never become indexable by
accident. New routes are classified once, on their declaration in
`frontend/src/routes/*Routes.ts`; `App.tsx`, the SEO table, `robots.txt`, the sitemap, the
prerendered HTML shells and the nav all derive from that declaration.

## Sources of truth

The policy is expressed in one place per surface. None of them duplicates another.

- `frontend/src/routes/*Routes.ts` — one declaration per route (path, loader, layout,
  SEO classification, nav placement), collected by
  `frontend/src/routes/routeDeclarations.ts`.
- `frontend/src/seo/routeSeo.ts` — the indexability table derived from those declarations
  and the `matchRouteSeo` lookup used by the client `Seo` head manager.
- `frontend/src/seo/Seo.tsx` — applies the table to `document.head` on navigation: one
  canonical link and `index, follow` for indexable routes; `noindex, nofollow` and no
  canonical for everything else.
- `frontend/scripts/generate-sitemap.mjs` — generates `sitemap.xml` and `robots.txt` from
  the declarations at build time (there is no hand-maintained `robots.txt` source). Only
  `/` is allowed; every non-indexable route family is `Disallow`ed.
- `frontend/scripts/generate-route-html.mjs` — prerenders per-route HTML metadata from the
  same table so crawlers see route-specific title, description, canonical, and robots tags
  without executing JavaScript.
- `vercel.json` — serves the built artifacts and applies `X-Robots-Tag: noindex, nofollow`
  to SPA routes other than the indexable landing page.

## Automated regression coverage

The policy is enforced across artifacts, so drift fails CI rather than shipping:

- `frontend/src/unit/seoRouteTable.test.ts` — the table's internal contract.
- `frontend/src/unit/seoIndexabilityPolicy.test.ts` — cross-artifact guard: every declared
  route is classified exactly once, and every non-indexable route is disallowed by the
  generated `robots.txt` prefix rules.
- `scripts/check_static_vercel_routing.mjs` — the committed `vercel.json` SPA-shell route
  enumeration must match the derived prerender path list exactly.
- `frontend/src/unit/sitemap.test.ts` and `frontend/scripts/generate-sitemap.test.mjs` — the
  sitemap lists exactly the indexable routes and nothing else.
- `frontend/src/unit/seoHtmlGeneration.test.ts` — the prerendered metadata generator.
- `frontend/src/test/issue-3068-seo-route-cleanup.spec.ts` — browser-level crawlability and
  redirect-chain behavior.
- `frontend/scripts/seo-launch-audit.test.mjs` — live-origin audit parsing and finding rules.

## Production launch audit

The regression suites above cover the generated frontend artifacts. They cannot
cover the deployed origin, because Vercel routing can serve a different document
or header set than the local build. Issue #3905
is that class of defect: the per-route HTML was built correctly, but the
deployment never served it.

`frontend/scripts/seo-launch-audit.mjs` audits a live origin against the same
canonical table and reports what the deployment actually serves:

```bash
pnpm --filter frontend run audit:seo-launch -- --base-url https://comic-pile.vercel.app
```

It checks that every indexable route serves one stable canonical URL and is not
blocked, that every utility and authenticated route carries an explicit
`noindex` directive and is disallowed in `robots.txt`, and that the served
`robots.txt` and `sitemap.xml` agree with the canonical table. A route that is
only disallowed in `robots.txt` is a blocking finding, because `robots.txt`
prevents crawling rather than indexing.

The audit also renders the launch evidence record used by the manual steps: the
URL checklist for a Search Console inspection, the sitemap URL to submit, and
the operator steps that are still open. It never asserts that a manual step
happened. `frontend/scripts/seo-launch-audit.test.mjs` covers the parsing and
finding rules, and runs the whole audit against a local server that imitates
both a compliant deployment and the production regression.

## Manual launch steps

Some launch work cannot be done in code and must not be simulated by automation.
These steps are tracked separately from implementation issues so no factory can
claim they happened (see issue #3072):

1. Verify the production ComicPile origin in Google Search Console.
2. Submit the production `sitemap.xml` after the sitemap and indexability work ships.
3. Inspect the landing page and other intended public URLs for crawl/index status, and
   confirm authenticated URLs are not indexed.
4. Record the baseline indexed-page count and search impressions/clicks with the date.
5. Identify realistic, product-relevant off-site discovery opportunities and pursue only
   legitimate, earned links.

The operator procedure for all five steps, the machine-readable launch record, and the
rules for legitimate outreach live in
[`docs/operations/SEO_LAUNCH_RUNBOOK.md`](operations/SEO_LAUNCH_RUNBOOK.md).

Automated work stops at producing the crawlable, policy-correct surface and its regression
coverage. It does not verify Search Console ownership, submit sitemaps, or earn backlinks.
