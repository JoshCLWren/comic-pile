/**
 * Seed the real shared-definition catalog for Chromium acceptance.
 *
 * Production and the regression database create `global_cbl_definitions` rows
 * with the V12/V13 backfill; there is deliberately no POST-create API. The
 * browser spec still needs real API-backed catalog rows, so this helper writes
 * the same canonical tables the backfill writes and then lets every reader
 * action (discovery, adoption, progress, removal) go through the real HTTP API.
 */
import { execFileSync } from 'node:child_process'

const DEFINITION_KEY_PREFIX = 'e2e:shared-definition:'

export interface SeededDefinitionReader {
  threadId: number
  issueIds: [number, number]
}

export interface SeededSharedDefinition {
  definitionId: number
  definitionKey: string
  definitionName: string
  readerA: SeededDefinitionReader
  readerB: SeededDefinitionReader
  cleanup: () => void
}

function databaseUrl(): string {
  const url = process.env.RUST_ROLL_DATABASE_URL
  if (!url) {
    throw new Error(
      'RUST_ROLL_DATABASE_URL is required to seed shared CBL definitions for this Chromium spec',
    )
  }
  return url
}

function literal(value: string): string {
  return `'${value.replaceAll("'", "''")}'`
}

function psql(sql: string): string {
  return execFileSync(
    'psql',
    [
      databaseUrl(),
      '--no-psqlrc',
      '--set',
      'ON_ERROR_STOP=1',
      // --quiet suppresses the `INSERT 0 1` command tag so a RETURNING
      // statement emits exactly the id line this helper parses.
      '--quiet',
      '--tuples-only',
      '--no-align',
      '--command',
      sql,
    ],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
  ).trim()
}

function scalar(sql: string): string {
  const rows = psql(sql).split('\n').filter((row) => row.length > 0)
  if (rows.length !== 1) {
    throw new Error(`Expected one row from seed query, got ${rows.length}: ${sql}`)
  }
  return rows[0]
}

function numericId(sql: string): number {
  const value = Number(scalar(sql))
  if (!Number.isSafeInteger(value) || value <= 0) {
    throw new Error(`Seed query did not return a positive integer id: ${sql}`)
  }
  return value
}

export function seedSharedDefinition(input: {
  label: string
  authorityUserId: number
  otherReaderUserId: number
}): SeededSharedDefinition {
  const { label, authorityUserId, otherReaderUserId } = input
  const definitionKey = `${DEFINITION_KEY_PREFIX}${label}`
  const definitionName = `AAA Shared Definition ${label}`

  // A scheduled/manual rerun shares one database. Retire earlier acceptance
  // definitions so the bounded 20-row discovery page always includes this run.
  psql(`DELETE FROM global_cbl_definitions WHERE definition_key LIKE '${DEFINITION_KEY_PREFIX}%';`)

  const definitionId = numericId(`
    INSERT INTO global_cbl_definitions
      (definition_key, name, description, mode, authority_user_id, created_at, updated_at)
    VALUES
      (${literal(definitionKey)}, ${literal(definitionName)},
       'Shared definition for two-reader Chromium acceptance', 'strict',
       ${authorityUserId}, now(), now())
    RETURNING id;
  `)

  const externalIdentityIds = [1, 2].map((position) =>
    numericId(`
      INSERT INTO external_identities
        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
      VALUES
        ('comicvine', 'issue', ${literal(`e2e-shared-${label}-${position}`)},
         '{}'::json, now(), now())
      RETURNING id;
    `),
  )

  function seedReaderGraph(userId: number, readerLabel: string): SeededDefinitionReader {
    const threadId = numericId(`
      INSERT INTO threads
        (title, format, issues_remaining, queue_position, status, created_at, user_id, total_issues)
      VALUES
        (${literal(`Shared Series ${readerLabel} ${label}`)}, 'Comic', 2, 1, 'active', now(),
         ${userId}, 2)
      RETURNING id;
    `)
    // SAFETY: issueIds are always [1, 2] because they are hardcoded test identities
    // in the shared definition seed schema, matching the external identities above.
    const issueIds = [1, 2].map((position) =>
      numericId(`
        INSERT INTO issues (thread_id, issue_number, status, created_at, "position")
        VALUES (${threadId}, ${literal(String(position))}, 'unread', now(), ${position})
        RETURNING id;
      `),
    ) as [number, number] // SAFETY: issueIds are always [1, 2] because they are hardcoded test identities matching the shared definition seed schema
    for (const [index, issueId] of issueIds.entries()) {
      psql(`
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, confidence,
           created_at, updated_at, evidence_json)
        VALUES
          (${issueId}, ${externalIdentityIds[index]}, 'confirmed', 'e2e-shared-definition',
           1.0, now(), now(), '{}'::json);
      `)
    }
    return { threadId, issueIds }
  }

  const readerA = seedReaderGraph(authorityUserId, 'authority')
  const readerB = seedReaderGraph(otherReaderUserId, 'other')

  for (const [position, externalIdentityId] of externalIdentityIds.entries()) {
    psql(`
      INSERT INTO global_cbl_definition_entries
        (definition_id, "position", issue_id, external_issue_identity_id,
         is_checkpoint, checkpoint_target_issue_ids, gate, created_at)
      VALUES
        (${definitionId}, ${position}, ${readerA.issueIds[position]}, ${externalIdentityId},
         false, '[]'::json, 'none', now());
    `)
  }

  return {
    definitionId,
    definitionKey,
    definitionName,
    readerA,
    readerB,
    cleanup: () => {
      // Adoption generated one custom CBL list per reader; these users are
      // synthetic and own nothing else, so remove their lists with the
      // definition before tearing down the seeded graph.
      psql(`
        DELETE FROM global_cbl_definitions WHERE id = ${definitionId};
        DELETE FROM custom_cbl_lists WHERE user_id IN (${authorityUserId}, ${otherReaderUserId});
        DELETE FROM threads WHERE id IN (${readerA.threadId}, ${readerB.threadId});
        DELETE FROM external_identities WHERE id IN (${externalIdentityIds.join(', ')});
      `)
    },
  }
}
