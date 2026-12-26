# ComicPile documentation

This directory is the authoritative index for documentation that must remain versioned with ComicPile code. Human-facing explanations that do not need atomic code review belong in the GitHub Wiki once the migration tracked by #879 is complete.

## Documentation ownership

Use the repository for contracts that must change with code: engineering rules, factory policy, API and architecture contracts, migrations, operational recovery procedures, test instructions, and release-pipeline contracts. Use the Wiki for owner-oriented architecture overviews, feature terminology, FAQs, troubleshooting narratives, and historical decisions that do not need to ship atomically with code.

Do not create a new Markdown file just because a topic needs notes. Extend the existing canonical document when one exists. New root-level Markdown files are exceptional and must be added deliberately to the documentation validation allowlist.

## Current production truth

ComicPile deploys production from `main` on Vercel. The frontend is a static Vite build and the production workflow regenerates ingress, strips retired function entries, and deploys a single native Rust API handler (`api/native_api.rs`) for `/api/*`. PostgreSQL is hosted by Neon and schema changes run through the Rust refinery runner (`native/migrate`). Pull requests are validated locally and in GitHub Actions; Vercel Preview environments are intentionally unsupported. Fly.io and Railway are historical deployment experiments, not current deployment targets.



What’s New is backed by the release API and Neon release ledger. A dedicated post-merge release writer publishes and reconciles user-facing release notes. `docs/changelog.md` and `docs/changelog.d/` are frozen historical migration sources retained only for provenance; they are not runtime inputs or pull-request requirements.

## Start here

- [Project README](../README.md): project overview and local-development entry point.
- [Code of Conduct](../CODE_OF_CONDUCT.md): community participation and enforcement expectations.
- [Deployment](DEPLOYMENT.md): maintained Vercel/Neon production architecture and the Neon self-hosting path.
- [Public SEO surface](SEO_PUBLIC_SURFACE.md): crawlable public routes, indexability policy, and the production launch audit.
- [SEO launch runbook](operations/SEO_LAUNCH_RUNBOOK.md): operator steps for Search Console ownership, sitemap submission, index inspection, baseline metrics, and legitimate off-site discovery.
- [Agent engineering rules](../AGENTS.md): mandatory repository conventions for coding agents.
- [Manual QA behavior inventory](manual-qa/README.md): agent-friendly workflows and expected outcomes for manual product QA.
- [Comic-faced dice browser evidence](evidence/README-6044.md): issue #6044 Chromium WebGL fixture matrix and screenshots for the production dice renderer.
- [Roll motion browser evidence](evidence/README-6046.md): issue #6046 Chromium idle/roll/settle matrix, exact winner contract, warm denomination switch and screenshots.
- [Roll landing sequence browser evidence](evidence/issue-6793/README.md): issue #6793 authoritative Roll Again/action landing playback, frozen-snapshot fail-safe, ROLL-022 coverage, and the remaining production-acceptance note.
- [Reading Lists Night Shift browser evidence](evidence/issue-6034/README.md): issue #6034 canonical Reading List and CBL adoption cover matrix, deterministic fixtures, and screenshots.
- [Cover request budget browser evidence](evidence/issue-6725/README.md): issue #6725 integrated cover request budgets, warm A→B→A navigation guards and the read-only production repeat steps.
- [Dice cover sharpness browser evidence](evidence/issue-7087/README.md): issue #7087 sharp cover artwork on large comic-faced dice, bounded hero-to-medium fallback and reference-basis comparison from isolated browser fixtures.
- [Roll and Queue request fan-out](request-fanout-4276.md): issue #4276 exact request rows for Roll, Queue and the Read/Rate loop, pinned by the network-budget test.
- [Autonomous factory policy](./AUTONOMOUS_FACTORY_POLICY.md): canonical autonomous delivery lifecycle and merge policy.
- [Issue execution protocol](ISSUE_EXECUTION_PROTOCOL.md): issue ownership, implementation, validation, and closure procedure.
- [Factory GitHub visibility](./FACTORY_GITHUB_VISIBILITY.md): canonical factory labels and GitHub visibility rules.
- [Historical changelog](changelog.md): frozen pre-release-ledger source retained for provenance and auditability.
- [Release writer](RELEASE_WRITER.md): post-merge publication and reconciliation contract for the database release ledger.
- [API documentation](API.md): REST API contracts and examples.
- [Operational health](OPERATIONAL_HEALTH.md): native liveness, identity evidence, logging, and database-readiness checks.
- [Reading List runtime](READING_LIST_RUNTIME.md): canonical reading order, Roll eligibility, manual Read/Rate, and current rollout-setting behavior.
- [Read once per action plan](READ_ONCE_PLAN.md): issue #7616 plan for owner review to load the reading graph once per action and walk only the needed part.
- [Reading List authoring](api/READING_LIST_AUTHORING.md): v2 write contract, graph validation, confirmation, and known cycle-response discrepancy.
- [Roll bootstrap retirement](RUST_ROLL_BOOTSTRAP_CONTRACT.md): the deleted Roll bootstrap and session-initialization routes, what replaced them, and the guards that keep them retired.
- [Shared catalog identity](SHARED_CATALOG_CONTRACT.md): catalog identity tables, current native readers, and the accepted future-writer invariants.
- [Event context key inventory](event-context-key-inventory.md): every `events.context` key the Rust service reads, where it reads it, and the typed column that replaces it (#7602).
- [Rate limiting](rate_limiting.md): native auth lockout/limiter and provider backoff behavior.
- [React architecture](REACT_ARCHITECTURE.md): frontend architecture, TanStack Query server-state layer, and build structure.
- [Database save/load](DATABASE_SAVE_LOAD.md): backup, import/export, and recovery procedures.
- [Historical comic dependencies guide](COMIC_DEPENDENCIES_GUIDE.md): Python-era dependency design retained as provenance; use [Reading List runtime](READING_LIST_RUNTIME.md) for current execution rules.
- [Historical production-to-local clone workflow](prod-clone-workflow.md): retired Python clone tooling; use [Database save/load](DATABASE_SAVE_LOAD.md) for the supported PostgreSQL-native backup and loopback-only restore procedure.
- [Git hooks](GIT_HOOKS.md): repository quality hooks.
- [GitHub Wiki handoff](WIKI_HANDOFF.md): the exact owner-only steps and required Wiki navigation for completing #879 when the Wiki remote cannot be managed by the factory connector.
- [Markdown reconciliation handoff](MARKDOWN_RECONCILIATION_HANDOFF.md): point-in-time inventory accounting, source evidence, validation results and unresolved discrepancies for issue #5757; historical record, not operating instructions.

## Before and after

The migration replaces several competing or obsolete entry points with one repository hub and one future Wiki surface:

| Before | After | Ownership |
| --- | --- | --- |
| Large root `README.md` mixed project setup with long-form guidance | Concise `README.md` links into this hub | Repository |
| `docs/INDEX.md` duplicated documentation navigation | `docs/README.md` is the single repository documentation index | Repository | <!-- docs-path-check: ignore -->
| `ROLLBACK.md` and `TECH_DEBT.md` presented stale historical guidance as active documentation | Useful history remains in Git history; current procedures live in canonical runbooks or the Wiki | Git history / Wiki |
| `docs/railway-load-testing.md` and `docs/performance-experiment-reconnaissance.md` described retired deployment experiments | Current production truth is Vercel + Neon; historical context belongs in the Wiki | Repository contracts / Wiki | <!-- docs-path-check: ignore -->
| Markdown files had no exhaustive ownership record | Documentation CI renders the exhaustive Markdown inventory on demand without committing shared generated state | CI artifact |
| Human-facing architecture and troubleshooting material competed with code-coupled contracts | `docs/WIKI_HANDOFF.md` defines the structured Wiki and links code-coupled topics back here | Wiki / Repository |

The inventory generator remains available for audits through the Documentation workflow's `markdown-inventory` artifact. The rendered inventory is intentionally not committed: Markdown files can still change concurrently, and a tracked generated inventory would turn unrelated pull requests into conflicts over shared generated state.

## Documentation maintenance

`node scripts/check_doc_code_paths.mjs` fails the required CI Summary when current docs cite a code path in backticks that no longer exists (offline, no network). Mark intentionally historical material with `<!-- docs-path-check: ignore -->` on the line or `<!-- docs-path-check: historical -->` in the file; `docs/issue-plans/` and changelogs are exempt. `scripts/check_markdown_docs.py` is the repository-side guard for local Markdown links, their heading/anchor fragments, undocumented root-level Markdown sprawl, and affirmative present-tense claims that the retired FastAPI/SQLAlchemy/Alembic stack is current. Negations, historical/superseded notices, explicit `docs-path-check: ignore` lines and fenced examples are exempt, so preserved provenance remains valid. `scripts/generate_markdown_inventory.py` provides the exhaustive file-by-file audit when needed, while CI keeps its output artifact-only so documentation validation cannot create a repository-wide coordination bottleneck.

`scripts/check_agent_context.py` keeps agent-facing text honest: it enforces byte and line budgets for `AGENTS.md`, scoped instructions, skills and prompts; rejects a skill whose front-matter name does not match its directory; rejects long instruction sentences duplicated in another agent file or copied from `.greptile/config.json`; and rejects edits to frozen changelog provenance when given `--base`. `python3 scripts/agent_check.py` selects the push gates for the files a change touches. Both run in the required CI Summary.


Do not commit `docs/MARKDOWN_INVENTORY.md`; generate the inventory locally or download the Documentation workflow artifact when an audit requires it. <!-- docs-path-check: ignore -->

Link, anchor and code-path checks do not prove semantic accuracy. When runtime behavior changes, reconcile active documents against the router, generated contracts, real callers, configuration and workflows; record unresolved contradictions in the existing issue or PR handoff rather than presenting them as intended behavior.

The anchor check resolves `#fragment` links against headings published by the target Markdown file, including setext headings, explicit HTML `id`/`name` attributes, and GitHub's duplicate-heading suffixes. Links inside fenced code examples and fragments on non-Markdown files (code symbols or line references) are illustrative and are not checked; keep real cross-document navigation in prose where the guard can validate it.

For a full documentation reconciliation, classify every tracked Markdown file as active, historical/superseded, generated/fixture, frozen changelog provenance, or issue-scoped. The inventory generator's #879 disposition is ownership advice, not lifecycle proof. Correct active guidance in place; give stale historical material an explicit status and replacement link; keep issue plans and frozen changelogs as provenance rather than current instructions. Point-in-time audit records such as the [Markdown reconciliation handoff](MARKDOWN_RECONCILIATION_HANDOFF.md) are evidence, not operating instructions, and carry the historical status marker. In a Git checkout, both Markdown checks use the tracked-file scope so untracked/ignored overlays and locally excluded files cannot invalidate PR documentation; non-Git test fixtures retain a directory-walk fallback.

Historical implementation notes and explorations should live in the Wiki or Git history, not beside current operational instructions.
