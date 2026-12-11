import { execSync } from 'node:child_process'
import { expect, test } from '@playwright/test'
import { loginUser, registerUser } from './helpers'

/**
 * Seed one shared global CBL definition owned by a throwaway authority user.
 *
 * The definition is created directly in the e2e database (real API state, no
 * mocked frontend responses) because the product has no public "create shared
 * definition" endpoint; adoption/removal are exercised through the real UI and
 * API. The row is minimal (no entries) so adoption succeeds for any reader
 * without requiring per-reader issue identity mappings.
 */
function seedSharedDefinition(name: string): number {
  const databaseUrl = process.env.RUST_ROLL_DATABASE_URL || process.env.DATABASE_URL
  if (!databaseUrl) {
    throw new Error('RUST_ROLL_DATABASE_URL or DATABASE_URL is required to seed shared CBL definition state')
  }

  const sql = `
    WITH authority AS (
      INSERT INTO users (username, email, password_hash, created_at)
      VALUES ('cbl-authority-${Date.now()}', 'cbl-authority-${Date.now()}@example.com', '!', NOW())
      RETURNING id
    ), definition AS (
      INSERT INTO global_cbl_definitions (
        definition_key, name, description, mode, authority_user_id,
        authority_custom_cbl_list_id, source_cbl_source_list_id,
        source_revision_sha, source_content_hash, created_at, updated_at
      )
      SELECT
        'e2e-shared-${Date.now()}-${Math.floor(Math.random() * 100000)}',
        '${name.replace(/'/g, "''")}',
        'Shared definition seeded for browser integration coverage',
        'loose',
        authority.id,
        NULL,
        NULL,
        NULL,
        NULL,
        NOW(),
        NOW()
      FROM authority
      RETURNING id
    )
    SELECT id FROM definition;
  `

  const output = execSync(`psql "${databaseUrl}" -At -c ${JSON.stringify(sql)}`, {
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  }).trim()

  const definitionId = Number.parseInt(output.split(/\s+/)[0] ?? '', 10)
  if (!Number.isInteger(definitionId) || definitionId <= 0) {
    throw new Error(`Failed to seed shared CBL definition (psql output: ${output})`)
  }
  return definitionId
}

test('two synthetic readers adopt one shared definition independently (Chromium, API-backed)', async ({ browser, baseURL }) => {
  const suffix = Date.now()
  const definitionName = `Shared E2E Def ${suffix}`
  const definitionId = seedSharedDefinition(definitionName)

  const readerA = {
    username: `cbl-a-${suffix}`,
    email: `cbl-a-${suffix}@example.com`,
    password: 'SharedCblTest123!',
  }
  const readerB = {
    username: `cbl-b-${suffix}`,
    email: `cbl-b-${suffix}@example.com`,
    password: 'SharedCblTest123!',
  }

  const contextA = await browser.newContext({ baseURL })
  const contextB = await browser.newContext({ baseURL })

  try {
    const pageA = await contextA.newPage()
    const pageB = await contextB.newPage()

    await registerUser(pageA, readerA)
    await registerUser(pageB, readerB)

    // Reader A discovers the shared definition and adopts it.
    await pageA.goto('/cbl-sources')
    const cardA = pageA.getByTestId(`global-cbl-definition-${definitionId}`)
    await expect(cardA).toBeVisible()
    await expect(cardA).toContainText(definitionName)
    await expect(cardA.getByRole('button', { name: 'Adopt' })).toBeVisible()
    await cardA.getByRole('button', { name: 'Adopt' }).click()
    await expect(cardA.getByTestId(`global-cbl-adopted-${definitionId}`)).toHaveTextContent('Adopted')
    await expect(cardA.getByRole('link', { name: 'Open my list' })).toBeVisible()
    const readerAListHref = await cardA.getByRole('link', { name: 'Open my list' }).getAttribute('href')
    expect(readerAListHref).toMatch(/\/reading-lists\/\d+/)

    // Reader B sees the same definition but has independent (not-adopted) state.
    await pageB.goto('/cbl-sources')
    const cardB = pageB.getByTestId(`global-cbl-definition-${definitionId}`)
    await expect(cardB).toBeVisible()
    await expect(cardB).toContainText(definitionName)
    await expect(cardB.getByTestId(`global-cbl-adopted-${definitionId}`)).toHaveCount(0)
    await expect(cardB.getByRole('button', { name: 'Adopt' })).toBeVisible()

    // Reader B adopts the same definition; gets their own personal list.
    await cardB.getByRole('button', { name: 'Adopt' }).click()
    await expect(cardB.getByTestId(`global-cbl-adopted-${definitionId}`)).toHaveTextContent('Adopted')
    const readerBListHref = await cardB.getByRole('link', { name: 'Open my list' }).getAttribute('href')
    expect(readerBListHref).toMatch(/\/reading-lists\/\d+/)
    expect(readerBListHref).not.toBe(readerAListHref)

    // Reader A removes only their own adoption.
    await cardA.getByRole('button', { name: 'Remove adoption' }).click()
    await expect(cardA.getByRole('button', { name: 'Adopt' })).toBeVisible()
    await expect(cardA.getByTestId(`global-cbl-adopted-${definitionId}`)).toHaveCount(0)

    // The shared definition still exists and Reader B's adoption is unchanged.
    await pageB.reload()
    const cardBAfter = pageB.getByTestId(`global-cbl-definition-${definitionId}`)
    await expect(cardBAfter).toBeVisible()
    await expect(cardBAfter).toContainText(definitionName)
    await expect(cardBAfter.getByTestId(`global-cbl-adopted-${definitionId}`)).toHaveTextContent('Adopted')
    await expect(cardBAfter.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', readerBListHref!)

    // Reader B's personal list is still their own adopted list (independent enrollment/progress).
    await cardBAfter.getByRole('link', { name: 'Open my list' }).click()
    await expect(pageB).toHaveURL(new RegExp(`${readerBListHref!}$`))

    // Reader A can see the definition still exists after removing their own adoption.
    await pageA.reload()
    const cardAAfter = pageA.getByTestId(`global-cbl-definition-${definitionId}`)
    await expect(cardAAfter).toBeVisible()
    await expect(cardAAfter.getByRole('button', { name: 'Adopt' })).toBeVisible()
  } finally {
    await contextA.close()
    await contextB.close()
  }
})
