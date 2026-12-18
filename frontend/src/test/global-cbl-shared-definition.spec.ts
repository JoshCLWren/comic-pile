/**
 * #6294 local Chromium acceptance: two synthetic readers prove shared CBL
 * definitions, independent personal state, safe removal, propagated authored
 * edits, editor/reader/export, replacement/undo, strict/loose mode, and
 * Roll + Queue + Read Now parity. Fixtures are disposable local test data only.
 */
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { expect, test, type Page } from '@playwright/test'
import { isNumber, isObject } from '../utils/runtimeChecks'
import { authHeaders, createThread, registerUser } from './helpers'

function isLoopbackHost(hostname: string): boolean {
  if (hostname === 'localhost' || hostname === '::1' || hostname === '[::1]') return true
  const octets = hostname.split('.')
  return octets.length === 4 && octets.every(part => /^\d{1,3}$/.test(part) && Number(part) <= 255) && Number(octets[0]) === 127
}

function fixtureSql(sql: string): string {
  const db = new URL(process.env.RUST_ROLL_DATABASE_URL ?? 'postgresql://postgres:postgres@localhost:5437/comic_pile_test')
  if (!isLoopbackHost(db.hostname) || !['/comic_pile_e2e_regression', '/comic_pile_test'].includes(db.pathname) || db.search) {
    throw new Error('Shared list fixture requires the disposable local Chromium database')
  }
  return execFileSync('psql', ['-XAtq', '-v', 'ON_ERROR_STOP=1', '-d', db.href], { input: sql, encoding: 'utf8' }).trim()
}

type Reader = { page: Page; username: string; email: string; password: string; threadId: number; secondThreadId: number; thirdThreadId: number }
type ReaderState = {
  rollable: Array<{ threadId: number; issueId: number }>
  active: { threadId: number; issueId: number } | null
  eligibleIds: number[]
  eligibleThreadIds: number[]
}
type ListEntry = {
  issue_id: number
  thread_id: number
  availability: string
  status: string
  skipped: boolean
  gate: string
  explanation?: { is_blocked: boolean; blocking_reasons: string[] } | null
}
type ListState = { mode: string; entries: ListEntry[] }
type QueueState = { threads: Array<{ id: number; is_blocked: boolean }> }
type QueuePair = { threadId: number; issueId: number | null; blocked: boolean }
type ThreadDetail = { next_unread_issue_id: number | null }
type RollOffer = { thread_id: number; issue_id: number | null; next_issue_id: number | null }
type ReplacementPreview = {
  after: Array<{ issue_id: number }>
  content_hash: string
  revision_sha: string
  expected_updated_at: string
  overlap_decisions?: Array<{ continuing_external_identity_id: number; waiting_external_identity_id: number }>
}
type ReplacementSnapshot = { snapshot_id: number; expected_updated_at: string }
type SharedDefinitionRef = { revision: string; source_cbl_source_list_id: number | null }

async function setupReader(page: Page, role: string, stamp: number): Promise<Reader> {
  const username = `${role}${stamp}`
  await registerUser(page, { username, email: `${username}@example.com`, password: 'SharedCblTest123!' })
  const thread = await createThread(page, { title: `${role} first series ${stamp}`, issues_remaining: 2, total_issues: 2 })
  const second = await createThread(page, { title: `${role} second series ${stamp}`, issues_remaining: 2, total_issues: 2 })
  const third = await createThread(page, { title: `${role} marker series ${stamp}`, issues_remaining: 1, total_issues: 1 })
  return {
    page,
    username,
    email: `${username}@example.com`,
    password: 'SharedCblTest123!',
    threadId: Number(thread.id),
    secondThreadId: Number(second.id),
    thirdThreadId: Number(third.id),
  }
}

async function apiJson<T>(page: Page, path: string): Promise<T> {
  const response = await page.request.get(path, { headers: await authHeaders(page) })
  expect(response.ok(), await response.text()).toBe(true)
  // SAFETY: test helper returns the app's documented response contract; callers read only listed fields.
  return await response.json() as T
}

async function renderShared(page: Page, listId: number): Promise<void> {
  await page.goto(`/reading-lists/${listId}`)
  const check = page.getByRole('button', { name: 'Check for a shared definition' })
  const sharedOrder = page.getByRole('list', { name: 'Shared order' })
  await check.or(sharedOrder).first().waitFor({ state: 'visible' })
  if (await check.isVisible()) await check.click()
  await expect(sharedOrder).toBeVisible()
}

async function adoptDefinition(page: Page, name: string): Promise<number> {
  await page.goto('/reading-lists')
  await page.getByRole('link', { name: 'Discover', exact: true }).click()
  const card = page.getByRole('article', { name })
  await card.getByRole('button', { name: 'Preview' }).click()
  const preview = page.getByRole('dialog', { name })
  await preview.getByRole('button', { name: 'Add to my reading lists' }).click()
  const confirm = page.getByRole('dialog', { name: 'Add to my reading lists?' })
  await confirm.getByRole('button', { name: 'Add to my reading lists' }).click()
  await expect(preview).toContainText('Added to Following')
  await preview.getByRole('link', { name: 'Open my list' }).click()
  await expect(page.getByRole('list', { name: 'Shared order' })).toBeVisible()
  const listId = Number(page.url().split('/').pop())
  expect(Number.isSafeInteger(listId) && listId > 0).toBe(true)
  return listId
}

async function openAuthorDefinition(page: Page, definitionId: number, name: string): Promise<number> {
  await page.goto('/reading-lists')
  await page.getByRole('link', { name: 'Discover', exact: true }).click()
  const card = page.getByRole('article', { name })
  await expect(card).toContainText('Created by you')
  await expect(card.getByRole('button', { name: /Adopt|Remove/ })).toHaveCount(0)
  await expect(card.getByRole('link', { name: 'Open my list' })).toHaveCount(0)
  const response = await page.request.post(`/api/v2/globalCblDefinitions/${definitionId}/adoptions`, { headers: await authHeaders(page) })
  expect(response.ok(), await response.text()).toBe(true)
  const listId = Number((await response.json() as { custom_cbl_list_id: number }).custom_cbl_list_id)
  expect(Number.isSafeInteger(listId) && listId > 0).toBe(true)
  await page.reload()
  await page.getByRole('link', { name: 'Discover', exact: true }).click()
  const followed = page.getByRole('article', { name })
  await expect(followed).toContainText('Following')
  await followed.getByRole('link', { name: 'Open my list' }).click()
  await expect(page.getByRole('list', { name: 'Shared order' })).toBeVisible()
  return listId
}

function listEntries(listId: number): string {
  return fixtureSql(`
    SELECT COALESCE(json_agg(json_build_object(
      'issue_id',c.issue_id,'position',c.position,'skipped',c.skipped,'gate',c.gate,
      'is_checkpoint',c.is_checkpoint,'checkpoint_target_issue_ids',c.checkpoint_target_issue_ids,
      'status',i.status,'has_read_at',(i.read_at IS NOT NULL)
    ) ORDER BY c.position,c.id),'[]'::json)::text
    FROM custom_cbl_entries c JOIN issues i ON i.id=c.issue_id WHERE c.list_id=${listId};`)
}

function listOverlaps(listIds: number[]): string {
  const ids = listIds.join(',')
  return fixtureSql(`
    SELECT COALESCE(json_agg(json_build_object(
      'list_id',list_id,'continuing',continuing_external_identity_id,'waiting',waiting_external_identity_id
    ) ORDER BY id),'[]'::json)::text FROM custom_cbl_overlap_decisions WHERE list_id IN (${ids});`)
}

function personalSnapshot(listIds: number[]): string {
  const lists = listIds.map(id => JSON.parse(listEntries(id)))
  const overlaps = JSON.parse(listOverlaps(listIds))
  return JSON.stringify({ lists, overlaps })
}

async function history(page: Page): Promise<string> {
  const response = await page.request.get('/api/v2/activity?limit=100', { headers: await authHeaders(page) })
  expect(response.ok(), await response.text()).toBe(true)
  return JSON.stringify(await response.json())
}

async function readerState(page: Page): Promise<ReaderState> {
  const headers = await authHeaders(page)
  const eligibleResponse = await page.request.get('/api/v2/roll/eligible-issue-ids', { headers })
  expect(eligibleResponse.ok(), await eligibleResponse.text()).toBe(true)
  // SAFETY: server emits parallel issue_ids/thread_ids arrays; absent arrays mean an empty eligible pool.
  const eligible = await eligibleResponse.json() as { issue_ids?: number[]; thread_ids?: number[] }
  const eligibleIds = eligible.issue_ids ?? []
  const eligibleThreadIds = eligible.thread_ids ?? []
  // The pending offer is browser-owned now; read the exact stored selection
  // instead of a server pending pointer.
  const active = await page.evaluate(() => {
    const prefix = 'comicpile:roll-pending-selection:'
    for (let index = 0; index < localStorage.length; index += 1) {
      const key = localStorage.key(index)
      if (!key?.startsWith(prefix)) continue
      const raw = localStorage.getItem(key)
      if (!raw) continue
      const stored: unknown = JSON.parse(raw)
      if (!isObject(stored)) continue
      const { threadId, issueId } = stored
      if (!isNumber(threadId) || !isNumber(issueId)) continue
      return { threadId, issueId }
    }
    return null
  })
  const rollable = eligibleThreadIds.flatMap((threadId, index) => {
    const issueId = eligibleIds[index]
    return issueId == null ? [] : [{ threadId, issueId }]
  })
  return { rollable, active, eligibleIds, eligibleThreadIds }
}

async function listState(page: Page, listId: number): Promise<ListState> {
  const view = await apiJson<{ mode: string; entries: ListState['entries'] }>(page, `/api/v2/reading-lists/${listId}/reader`)
  return { mode: view.mode, entries: view.entries }
}

async function checkParity(label: string, readerPage: Page, listId: number, mode: 'strict' | 'loose'): Promise<void> {
  await renderShared(readerPage, listId)
  const headers = await authHeaders(readerPage)
  const key = `parity-${Date.now()}-${label}-${mode}`
  const reset = await readerPage.request.post('/api/v2/roll/reset', { headers, data: { idempotency_key: `reset-${key}` } })
  expect(reset.ok(), await reset.text()).toBe(true)
  const offered = await readerPage.request.post('/api/v2/roll/offer', { headers, data: { idempotency_key: `offer-${key}`, snoozed_thread_ids: [] } })
  expect(offered.ok(), await offered.text()).toBe(true)
  // SAFETY: RollOfferResponse; the test reads only the offered thread/issue identity.
  const offer = await offered.json() as RollOffer
  expect(offer.thread_id, `${label} ${mode} offered thread`).toBeGreaterThan(0)

  const [state, list, queueResponse] = await Promise.all([
    readerState(readerPage),
    listState(readerPage, listId),
    readerPage.request.get('/api/v2/threads?collection=active&page_size=50', { headers }),
  ])
  expect(queueResponse.ok(), await queueResponse.text()).toBe(true)
  // SAFETY: Queue list response is ThreadListResponse; test reads id/is_blocked only.
  const queue = await queueResponse.json() as QueueState
  expect(list.mode).toBe(mode)
  expect(state.eligibleIds.length, `${label} ${mode} eligible pool`).toBeGreaterThan(0)
  expect(state.rollable.length + (state.active ? 1 : 0), `${label} ${mode} Roll frontier`).toBeGreaterThan(0)

  const active = state.active
  expect(active, `${label} ${mode} pending Read Now`).not.toBeNull()
  if (active == null) throw new Error(`${label} ${mode} pending Read Now is missing`)
  expect(active.threadId, `${label} ${mode} Read Now thread matches the offer`).toBe(offer.thread_id)
  expect(active.issueId, `${label} ${mode} Read Now issue matches the offer`).toBe(offer.issue_id ?? offer.next_issue_id)
  expect(state.eligibleIds, `${label} ${mode} active Read Now issue`).toContain(active.issueId)

  const listAvailable: number[] = []
  for (const entry of list.entries) {
    if (entry.status === 'read') {
      expect(state.eligibleIds, `${label} ${mode} read list entry ${entry.issue_id}`).not.toContain(entry.issue_id)
      continue
    }
    if (entry.skipped) continue
    if (entry.availability === 'available') {
      listAvailable.push(entry.issue_id)
      expect(state.eligibleIds, `${label} ${mode} available list entry ${entry.issue_id}`).toContain(entry.issue_id)
    } else {
      expect(state.eligibleIds, `${label} ${mode} ${entry.availability} list entry ${entry.issue_id}`).not.toContain(entry.issue_id)
    }
  }
  expect(listAvailable.length, `${label} ${mode} list-available frontier`).toBeGreaterThan(0)

  const second = list.entries[1]
  expect(second, `${label} ${mode} second entry`).toBeDefined()
  if (!second) throw new Error(`${label} ${mode} second entry is missing`)
  expect(second.status).not.toBe('read')
  expect(second.skipped).toBe(false)
  expect(second.gate).toBe('none')
  if (mode === 'strict') {
    expect(second.availability, `${label} strict second entry availability`).toBe('blocked')
    expect(second.explanation?.is_blocked, `${label} strict second entry explanation`).toBe(true)
    expect(second.explanation?.blocking_reasons.join(' '), `${label} strict second entry reason`).toMatch(/Strict order/)
    expect(state.eligibleIds, `${label} strict second entry excluded`).not.toContain(second.issue_id)
  } else {
    expect(second.availability, `${label} loose second entry availability`).toBe('available')
    expect(state.eligibleIds, `${label} loose second entry eligible`).toContain(second.issue_id)
  }

  for (const item of state.rollable) {
    expect(item.threadId).toBeGreaterThan(0)
    expect(item.issueId).toBeGreaterThan(0)
    expect(state.eligibleIds, `${label} ${mode} Roll issue`).toContain(item.issueId)
  }

  const queuePairs: QueuePair[] = await Promise.all(queue.threads.map(async thread => {
    const detail = await apiJson<ThreadDetail>(readerPage, `/api/v2/threads/${thread.id}`)
    return { threadId: thread.id, issueId: detail.next_unread_issue_id, blocked: thread.is_blocked }
  }))
  expect(queuePairs.length, `${label} ${mode} Queue rows`).toBeGreaterThan(0)
  for (const item of queuePairs) {
    if (item.issueId == null) continue
    if (item.blocked) {
      expect(state.eligibleIds, `${label} ${mode} blocked Queue issue ${item.threadId}`).not.toContain(item.issueId)
    } else {
      expect(state.eligibleIds, `${label} ${mode} Queue issue ${item.threadId}`).toContain(item.issueId)
    }
  }
  const activePair = queuePairs.find(pair => pair.threadId === active.threadId)
  expect(activePair, `${label} ${mode} Read Now thread in Queue`).toBeDefined()
  expect(activePair?.issueId, `${label} ${mode} Read Now issue equals Queue frontier`).toBe(active.issueId)
  expect(activePair?.blocked, `${label} ${mode} Read Now thread unblocked`).toBe(false)
  if (mode === 'strict') {
    expect(queuePairs.some(pair => pair.blocked && pair.issueId != null), `${label} strict blocked Queue row`).toBe(true)
  }
}

test('two synthetic readers share global CBL definitions with independent personal state and parity', async ({ browser, baseURL }) => {
  const authorCtx = await browser.newContext({ baseURL })
  const adopterCtx = await browser.newContext({ baseURL })
  const page = await authorCtx.newPage()
  const other = await adopterCtx.newPage()
  try {
    const stamp = Date.now()
    const customName = `000 custom shared ${stamp}`
    const sourceName = `000 source shared ${stamp}`
    const author = await setupReader(page, 'author', stamp)
    const adopter = await setupReader(other, 'adopter', stamp)
    const customKey = `custom-${stamp}`
    const sourceKeyA = `source-a-${stamp}`
    const sourceKeyB = `source-b-${stamp}`
    const sourceRevision = `rev-${stamp}`
    const sourceHash = `hash-${stamp}`
    const sourceLinkId = `source-list-${stamp}`

    fixtureSql(`
      INSERT INTO external_identities(provider,entity_type,external_id,metadata_json,created_at,updated_at)
      VALUES ('comicvine','issue','${customKey}','{}',now(),now()),('comicvine','issue','${sourceKeyA}','{}',now(),now()),
             ('comicvine','issue','${sourceKeyB}','{}',now(),now()),
             ('comicvine','series','s-a-${stamp}','{}',now(),now()),('comicvine','series','s-b-${stamp}','{}',now(),now());
      INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,evidence_source,confidence,created_at,updated_at,evidence_json)
      SELECT i.id,e.id,'confirmed','seed',1,now(),now(),'{}' FROM issues i CROSS JOIN external_identities e
      WHERE i.thread_id IN (${author.thirdThreadId},${adopter.thirdThreadId}) AND i.issue_number='1' AND e.external_id='${customKey}';
      INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,evidence_source,confidence,created_at,updated_at,evidence_json)
      SELECT i.id,e.id,'confirmed','seed',1,now(),now(),'{}' FROM issues i CROSS JOIN external_identities e
      WHERE i.thread_id IN (${author.threadId},${adopter.threadId}) AND i.issue_number='1' AND e.external_id='${sourceKeyA}';
      INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,evidence_source,confidence,created_at,updated_at,evidence_json)
      SELECT i.id,e.id,'confirmed','seed',1,now(),now(),'{}' FROM issues i CROSS JOIN external_identities e
      WHERE i.thread_id IN (${author.secondThreadId},${adopter.secondThreadId}) AND i.issue_number='1' AND e.external_id='${sourceKeyB}';
      INSERT INTO global_cbl_definitions(definition_key,name,authority_user_id,mode,description)
      SELECT '${customKey}','${customName}',user_id,'loose','custom shared definition' FROM threads WHERE id=${author.threadId};
      INSERT INTO global_cbl_definition_entries(definition_id,position,external_issue_identity_id)
      SELECT d.id,0,e.id FROM global_cbl_definitions d,external_identities e WHERE d.definition_key='${customKey}' AND e.external_id='${customKey}';`)

    // Read the author's marker issue through the canonical read-marker API so
    // threads.next_unread_issue_id, issues_remaining and the Roll/Read Now
    // frontier stay consistent instead of being desynchronized by raw SQL.
    const authorMarkerIssueId = Number(fixtureSql(`SELECT id FROM issues WHERE thread_id=${author.thirdThreadId} AND issue_number='1';`))
    expect(authorMarkerIssueId).toBeGreaterThan(0)
    const readMarker = await page.request.post(`/api/v2/issues/${authorMarkerIssueId}/read-markers`, { headers: await authHeaders(page) })
    expect(readMarker.status(), await readMarker.text()).toBe(204)

    const sourceListSqlId = Number(fixtureSql(`
      INSERT INTO cbl_sources(repository,revision_sha,synced_at,created_at,updated_at)
      VALUES ('local-shared-${stamp}','${sourceRevision}',now(),now(),now());
      INSERT INTO cbl_source_lists(source_id,source_path,name,declared_issue_count,content_hash,revision_sha,active,created_at,updated_at)
      SELECT id,'${sourceLinkId}.cbl','${sourceName}',3,'${sourceHash}','${sourceRevision}',true,now(),now()
      FROM cbl_sources WHERE repository='local-shared-${stamp}';
      SELECT id FROM cbl_source_lists WHERE source_path='${sourceLinkId}.cbl';`))
    expect(sourceListSqlId).toBeGreaterThan(0)
    fixtureSql(`
      INSERT INTO cbl_source_entries(list_id,position,series_name,issue_number,external_issue_identity_id,created_at)
      SELECT ${sourceListSqlId},0,'first','1',id,now() FROM external_identities WHERE external_id='${sourceKeyA}';
      INSERT INTO cbl_source_entries(list_id,position,series_name,issue_number,external_issue_identity_id,created_at)
      SELECT ${sourceListSqlId},1,'second','1',id,now() FROM external_identities WHERE external_id='${sourceKeyB}';
      INSERT INTO cbl_source_entries(list_id,position,series_name,issue_number,external_issue_identity_id,created_at)
      SELECT ${sourceListSqlId},2,'marker','1',id,now() FROM external_identities WHERE external_id='${customKey}';
      INSERT INTO global_cbl_definitions(definition_key,name,authority_user_id,mode,description,source_cbl_source_list_id,source_content_hash,source_revision_sha)
      SELECT '${sourceKeyA}','${sourceName}',user_id,'strict','source shared definition',${sourceListSqlId},'${sourceHash}','${sourceRevision}' FROM threads WHERE id=${author.threadId};
      INSERT INTO global_cbl_definition_entries(definition_id,position,external_issue_identity_id)
      SELECT d.id,0,e.id FROM global_cbl_definitions d,external_identities e WHERE d.definition_key='${sourceKeyA}' AND e.external_id='${sourceKeyA}';
      INSERT INTO global_cbl_definition_entries(definition_id,position,external_issue_identity_id)
      SELECT d.id,1,e.id FROM global_cbl_definitions d,external_identities e WHERE d.definition_key='${sourceKeyA}' AND e.external_id='${sourceKeyB}';
      INSERT INTO global_cbl_definition_entries(definition_id,position,external_issue_identity_id)
      SELECT d.id,2,e.id FROM global_cbl_definitions d,external_identities e WHERE d.definition_key='${sourceKeyA}' AND e.external_id='${customKey}';
      INSERT INTO global_cbl_definition_source_links(definition_id,cbl_source_list_id,source_revision_sha,source_content_hash)
      SELECT id,${sourceListSqlId},'${sourceRevision}','${sourceHash}' FROM global_cbl_definitions WHERE definition_key='${sourceKeyA}';`)

    const ids = fixtureSql(`
      SELECT string_agg(id::text,',' ORDER BY definition_key) FROM global_cbl_definitions
      WHERE definition_key IN ('${customKey}','${sourceKeyA}');`)
    const [customDefId, sourceDefId] = ids.split(',').map(Number)
    expect(customDefId).toBeGreaterThan(0)
    expect(sourceDefId).toBeGreaterThan(0)

    const authorCustomList = await openAuthorDefinition(page, customDefId, customName)
    const adopterCustomList = await adoptDefinition(other, customName)
    expect(adopterCustomList).not.toBe(authorCustomList)
    const authorSourceList = await openAuthorDefinition(page, sourceDefId, sourceName)
    const adopterSourceList = await adoptDefinition(other, sourceName)
    expect(adopterSourceList).not.toBe(authorSourceList)

    // Catalog discovery, non-authority read-only editing, export, progress, skips, overlap.
    await renderShared(other, adopterSourceList)
    await expect(other.getByRole('list', { name: 'Shared order' })).toBeVisible()
    await expect(other.getByText('Only the author can edit this shared definition or replace its order.')).toBeVisible()
    await expect(other.getByRole('button', { name: 'Export shared order and my mapping' })).toBeVisible()
    await renderShared(page, authorCustomList)
    await expect(page.getByRole('list', { name: 'Shared order' })).toContainText('· read')
    await renderShared(other, adopterCustomList)
    await expect(other.getByRole('list', { name: 'Shared order' })).toContainText('· unread')
    const skip = other.getByRole('checkbox', { name: /Skip/ }).first()
    await skip.click()
    await expect(skip).toBeChecked()
    await expect.poll(() => fixtureSql(`SELECT skipped FROM custom_cbl_entries WHERE list_id=${adopterCustomList} ORDER BY position LIMIT 1;`)).toBe('t')

    fixtureSql(`
      INSERT INTO custom_cbl_overlap_decisions(user_id,list_id,continuing_external_identity_id,waiting_external_identity_id,created_at,updated_at)
      SELECT l.user_id,l.id,x.id,y.id,now(),now() FROM custom_cbl_lists l
      CROSS JOIN external_identities x CROSS JOIN external_identities y
      WHERE l.id IN (${adopterCustomList},${authorCustomList}) AND x.external_id='s-a-${stamp}' AND y.external_id='s-b-${stamp}';`)
    const listIds = [authorCustomList, adopterCustomList, authorSourceList, adopterSourceList]
    const personalBefore = personalSnapshot(listIds)
    const historyBefore = await Promise.all([history(page), history(other)])

    // Source-backed replacement preview + apply on the reader's shared view.
    await renderShared(page, authorSourceList)
    await page.getByRole('button', { name: 'Preview replacement from linked source' }).click()
    await expect(page.getByRole('button', { name: 'Use reviewed order' })).toBeEnabled()
    await page.getByRole('button', { name: 'Use reviewed order' }).click()
    await page.getByRole('button', { name: 'Save shared definition' }).click()
    await expect(page.getByText('Shared definition saved.')).toBeVisible()

    // Export shared order + own mapping; XML API check; reader flow.
    await renderShared(page, authorCustomList)
    const [download] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Export shared order and my mapping' }).click()])
    expect(download.suggestedFilename()).toContain('.json')
    const downloadedPath = await download.path()
    if (downloadedPath == null) throw new Error('Shared order download has no local path')
    const downloaded = readFileSync(downloadedPath, 'utf8')
    expect(downloaded).toContain('"entries"')
    expect(downloaded).toContain('"my_issue_id"')
    const exportResp = await page.request.get(`/api/v2/reading-lists/${authorCustomList}/export`, { headers: await authHeaders(page) })
    expect(exportResp.ok(), await exportResp.text()).toBe(true)
    const xml = await exportResp.text()
    expect(xml).toContain('<Book')
    expect(xml).toContain(`<Name>${customName}</Name>`) // source replacement above touched source only
    await renderShared(other, adopterCustomList)
    await other.getByRole('button', { name: 'Open reader' }).click()
    await expect(other.getByRole('button', { name: 'Close reader' })).toBeVisible()

    // Unauthorized edit + safeguards; shared authored edit propagation + conflict reload.
    const authorHeaders = await authHeaders(page)
    const adopterHeaders = await authHeaders(other)
    const customDef = await apiJson<SharedDefinitionRef & { name: string }>(page, `/api/v2/globalCblDefinitions/${customDefId}`)
    const unauthorizedBefore = await apiJson<{ name: string; revision: string }>(other, `/api/v2/globalCblDefinitions/${customDefId}`)
    const unauthorized = await other.request.patch(`/api/v2/globalCblDefinitions/${customDefId}`, { headers: adopterHeaders, data: { expected_revision: unauthorizedBefore.revision, name: `${customName} hijack` } })
    expect(unauthorized.status(), await unauthorized.text()).toBe(403)
    const unauthorizedAfter = await apiJson<{ name: string; revision: string }>(other, `/api/v2/globalCblDefinitions/${customDefId}`)
    expect(unauthorizedAfter).toMatchObject({ name: customDef.name, revision: customDef.revision })

    await renderShared(page, authorCustomList)
    await page.getByLabel('Name', { exact: true }).fill(`${customName} revised`)
    const conflictEdit = await page.request.patch(`/api/v2/globalCblDefinitions/${customDefId}`, { headers: authorHeaders, data: { expected_revision: customDef.revision, description: 'server edit wins first' } })
    expect(conflictEdit.ok(), await conflictEdit.text()).toBe(true)
    await page.getByRole('button', { name: 'Save shared definition' }).click()
    await expect(page.getByRole('alert')).toContainText(/definition changed/i)
    await page.getByRole('button', { name: 'Discard edits and reload' }).click()
    await expect(page.getByLabel('Description', { exact: true })).toHaveValue('server edit wins first')
    await page.getByLabel('Name', { exact: true }).fill(`${customName} revised`)
    await page.getByLabel('Description', { exact: true }).fill('revised shared description')
    await page.getByLabel('Mode', { exact: true }).selectOption('strict')
    await page.getByRole('button', { name: 'Save shared definition' }).click()
    await expect(page.getByText('Shared definition saved.')).toBeVisible()

    await renderShared(other, adopterCustomList)
    await expect(other.getByText(`${customName} revised · strict`, { exact: true })).toBeVisible({ timeout: 25000 })
    await expect(other.getByText('revised shared description', { exact: true })).toBeVisible()
    await expect(other.getByRole('checkbox', { name: /Skip/ }).first()).toBeChecked()
    expect(personalSnapshot(listIds)).toBe(personalBefore)
    expect(await Promise.all([history(page), history(other)])).toEqual(historyBefore)

    // List replacement + Undo on one adopter-owned list; shared definition + other reader unaffected.
    const replacementListId = adopterCustomList
    const beforeReplacement = listEntries(replacementListId)
    const beforeReplacementOverlaps = listOverlaps([replacementListId])
    const replacementHistoryBefore = await history(other)
    const sourceDef = await apiJson<SharedDefinitionRef>(page, `/api/v2/globalCblDefinitions/${sourceDefId}`)
    if (sourceDef.source_cbl_source_list_id == null) throw new Error('Source-backed definition has no linked source list')
    const replacementHeaders = await authHeaders(other)
    const previewResp = await other.request.post(`/api/v2/reading-lists/${replacementListId}/replacements:preview`, { headers: replacementHeaders, data: { source_list_id: sourceDef.source_cbl_source_list_id, series_decisions: {}, entry_decisions: {} } })
    expect(previewResp.ok(), await previewResp.text()).toBe(true)
    // SAFETY: response is ReplacementPreviewResponse; only reviewed ids/tokens and echoed choices are used.
    const preview = await previewResp.json() as ReplacementPreview
    const issueIds: number[] = []
    for (const item of preview.after) issueIds.push(item.issue_id)
    expect(issueIds.length, 'replacement preview has reviewed entries').toBeGreaterThan(0)
    const commit = await other.request.post(`/api/v2/reading-lists/${replacementListId}/replacements`, { headers: replacementHeaders, data: {
      source_list_id: sourceDef.source_cbl_source_list_id, content_hash: preview.content_hash, revision_sha: preview.revision_sha,
      expected_updated_at: preview.expected_updated_at, issue_ids: issueIds, confirm_manual_removals: true,
      series_decisions: {}, entry_decisions: {}, idempotency_key: `shared-replacement-${stamp}`,
      overlap_decisions: preview.overlap_decisions,
    } })
    expect(commit.ok(), await commit.text()).toBe(true)
    const afterReplacement = listEntries(replacementListId)
    expect(afterReplacement).not.toBe(beforeReplacement)
    expect(listOverlaps([replacementListId])).toBe(beforeReplacementOverlaps)
    const snapshotResp = await other.request.get(`/api/v2/reading-lists/${replacementListId}/replacement-snapshots/latest`, { headers: replacementHeaders })
    expect(snapshotResp.ok(), await snapshotResp.text()).toBe(true)
    // SAFETY: ReplacementSnapshotLatest response supplies snapshot_id + expected_updated_at for undo.
    const snapshot = await snapshotResp.json() as ReplacementSnapshot
    const undo = await other.request.post(`/api/v2/reading-lists/${replacementListId}/replacements:undo`, { headers: replacementHeaders, data: { snapshot_id: snapshot.snapshot_id, expected_updated_at: snapshot.expected_updated_at, idempotency_key: `undo-${snapshot.snapshot_id}` } })
    expect(undo.ok(), await undo.text()).toBe(true)
    expect(listEntries(replacementListId)).toBe(beforeReplacement)
    expect(listOverlaps([replacementListId])).toBe(beforeReplacementOverlaps)
    expect(await history(other)).toBe(replacementHistoryBefore)

    // Strict + loose canonical evaluator parity for each reader.
    for (const mode of ['strict', 'loose'] as const) {
      const currentSource = await apiJson<SharedDefinitionRef>(page, `/api/v2/globalCblDefinitions/${sourceDefId}`)
      const setMode = await page.request.patch(`/api/v2/globalCblDefinitions/${sourceDefId}`, { headers: authorHeaders, data: { expected_revision: currentSource.revision, mode } })
      expect(setMode.ok(), await setMode.text()).toBe(true)
      await checkParity('author', page, authorSourceList, mode)
      await checkParity('adopter', other, adopterSourceList, mode)
    }

    // The strict/loose checks above prove the second entry is blocked in strict
    // mode and available in loose mode for each reader, with the Queue, Roll and
    // Read Now pools agreeing on both the included and excluded issues.

    // Safe removal: one adoption disappears; definition + other reader remain intact.
    await renderShared(other, adopterCustomList)
    await other.getByRole('button', { name: 'Delete', exact: true }).click()
    const deleteDialog = other.getByTestId('delete-custom-cbl-dialog')
    await deleteDialog.getByRole('button', { name: 'Delete custom CBL' }).click()
    await expect(deleteDialog).toBeHidden()
    await other.goto('/reading-lists')
    await other.getByRole('link', { name: 'Discover', exact: true }).click()
    const card = other.getByRole('article', { name: `${customName} revised` })
    await expect(card.getByRole('button', { name: 'Preview' })).toBeVisible()
    await expect(card.getByRole('link', { name: 'Open my list' })).toHaveCount(0)
    const afterRemoval = await apiJson<{ adopter_count: number; my_custom_cbl_list_id: number | null }>(page, `/api/v2/globalCblDefinitions/${customDefId}`)
    expect(afterRemoval.adopter_count).toBe(1)
    expect(afterRemoval.my_custom_cbl_list_id).toBe(authorCustomList)
    await renderShared(page, authorCustomList)
    await expect(page.getByRole('list', { name: 'Shared order' })).toContainText('· read')
  } finally {
    await authorCtx.close()
    await adopterCtx.close()
  }
})
