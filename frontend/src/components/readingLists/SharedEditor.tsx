import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { customCBLApi, type CustomCBL, type SharedDefinition, type ReplacementPreviewResult } from '../../services/api-custom-cbl'
import { getApiErrorStatus } from '../../utils/apiError'
import { queryKeys } from '../../query/queryKeys'
import { invalidateAfterReaderProgress, refreshSharedDefinition } from '../../query/cacheEffects'
import { buildWritePayload } from '../customCBLBuilderHelpers'
import { ReadingListReader } from '../ReadingListReader'
import { action, type useSharedList } from './sharedDefinitionQueries'

const field = 'min-h-11 max-w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2 text-base'
type Entry = SharedDefinition['entries'][number]

function sharedRows(definition: SharedDefinition, list: Pick<CustomCBL, 'entries'>) {
  // A personal skip save may compact participation positions. Unresolved slots
  // belong to the authored sequence and never consume a mapped issue.
  const missing = new Map(definition.my_unresolved_references.map(ref => [ref.position, ref]))
  let index = 0
  return definition.entries.map(entry => {
    const ref = missing.get(entry.position)
    const issue = ref ? undefined : list.entries[index++]
    return { entry, issue, label: issue ? `${issue.series_name} #${issue.issue_number}`
      : `Unresolved: ${ref?.series_name ?? 'Issue'} #${ref?.issue_number ?? entry.external_issue_identity_id ?? entry.position + 1}` }
  })
}

export function SharedOrder({ definition, list }: { definition: SharedDefinition; list: CustomCBL }) {
  const rows = sharedRows(definition, list)
  const exportOrder = () => {
    const projection = rows.map(({ entry, issue, label }) => ({
      ...entry, label, my_issue_id: issue?.issue_id ?? null, status: issue?.status ?? 'unresolved', skipped: issue?.skipped ?? false,
    }))
    const file = JSON.stringify({ name: definition.name, mode: definition.mode, description: definition.description,
      entries: projection, unresolved: definition.unresolved_references, my_unresolved: definition.my_unresolved_references }, null, 2)
    const link = document.createElement('a')
    link.download = `${definition.name}.json`
    link.href = URL.createObjectURL(new Blob([file], { type: 'application/json' }))
    link.click()
    URL.revokeObjectURL(link.href)
  }
  return <section className="space-y-2">
    <h3 className="font-bold">{definition.name} · {definition.mode}</h3>
    <p>{definition.description}</p>
    <ol aria-label="Shared order" className="list-decimal pl-6">
      {rows.map(({ entry, issue, label }) => <li key={entry.id}>{label} · {issue?.status} {issue?.skipped && '· Skipped'} · Gate: {entry.gate}
        {entry.is_checkpoint && ` · Checkpoint ${entry.checkpoint_target_issue_ids.join(', ')}`}</li>)}
    </ol>
    {definition.unresolved_references.map(ref => <p key={ref.id}>Unresolved at {ref.position + 1}: {ref.series_name} #{ref.issue_number}</p>)}
    <button className={action} onClick={exportOrder}>Export shared order and my mapping</button>
  </section>
}

function PersonalControls({ list }: { list: CustomCBL }) {
  const client = useQueryClient()
  const overlaps = useQuery({ queryKey: queryKeys.customCBLs.overlaps(list.id), queryFn: () => customCBLApi.overlaps(list.id) })
  const [continuing, setContinuing] = useState('')
  const [waiting, setWaiting] = useState('')
  const personal = useMutation({
    mutationFn: async (change: { skip: number } | { remove?: number }) => {
      if ('skip' in change) {
        const entries = list.entries.map(item => item.issue_id === change.skip ? { ...item, skipped: !item.skipped } : item)
        await customCBLApi.update(list.id, buildWritePayload(list.name, list.description ?? '', list.mode, entries, null, null, list.updated_at))
      } else if (overlaps.data) {
        if (change.remove) await customCBLApi.removeOverlap(list.id, change.remove, overlaps.data.updated_at)
        else await customCBLApi.saveOverlap(list.id, { continuing_volume_id: continuing, waiting_volume_id: waiting, expected_updated_at: overlaps.data.updated_at })
      }
    },
    onSuccess: () => invalidateAfterReaderProgress(client),
  })
  const choices = overlaps.data?.candidate_volumes ?? []
  const options = choices.map(item => <option key={item.volume_id} value={item.volume_id}>{item.thread_title}</option>)
  return <fieldset disabled={personal.isPending} className="space-y-2">
    <legend className="font-bold">My skips and overlap choices</legend>
    {list.entries.map(item => <label key={item.issue_id} className="block">
      <input type="checkbox" checked={item.skipped} onChange={() => personal.mutate({ skip: item.issue_id })} /> Skip {item.series_name} #{item.issue_number}
    </label>)}
    {overlaps.data?.decisions?.map(item => <p key={item.id}>{item.continuing_volume_id} before {item.waiting_volume_id} <button className={action} onClick={() => personal.mutate({ remove: item.id })}>Remove my choice</button></p>)}
    {choices.length > 1 && <div className="flex flex-wrap gap-2">
      <select className={field} aria-label="Continue first" value={continuing} onChange={e => setContinuing(e.target.value)}><option value="">Continue first</option>{options}</select>
      <select className={field} aria-label="Wait until later" value={waiting} onChange={e => setWaiting(e.target.value)}><option value="">Wait until later</option>{options}</select>
      <button className={action} disabled={!continuing || !waiting || continuing === waiting} onClick={() => personal.mutate({})}>Save my choice</button>
    </div>}
    {(personal.isError || overlaps.isError) && <p role="alert">Unable to load or save personal choices. Refresh and try again.</p>}
  </fieldset>
}

function fromSource(preview: ReplacementPreviewResult, definition: SharedDefinition, list: CustomCBL): Entry[] {
  const byIssue = new Map(sharedRows(definition, list).map(row => [row.issue?.issue_id, row.entry]))
  return preview.after.map((item, position) => {
    const existing = byIssue.get(item.issue_id)
    return {
      ...(existing ?? {}),
      id: existing?.id ?? -item.issue_id,
      position,
      issue_id: item.issue_id,
      external_issue_identity_id: existing?.external_issue_identity_id ?? null,
      is_checkpoint: item.is_checkpoint,
      gate: item.gate,
      checkpoint_target_issue_ids: item.checkpoint_target_issue_ids ?? [],
    }
  })
}

function issueIds(entries: Entry[]): Array<number | undefined> {
  return entries.map(entry => entry.issue_id ?? entry.external_issue_identity_id ?? undefined)
}
interface IssueIdChange { position: number; before: number | null; after: number | null }
function diffIssueIds(before: Array<number | null | undefined>, after: Array<number | null | undefined>): IssueIdChange[] {
  const rows: IssueIdChange[] = []
  for (let index = 0; index < Math.max(before.length, after.length); index += 1) {
    const row: IssueIdChange = { position: index + 1, before: before[index] ?? null, after: after[index] ?? null }
    if (row.before !== row.after) rows.push(row)
  }
  return rows
}

function AuthoredFields({ definition, list }: { definition: SharedDefinition; list: CustomCBL }) {
  const client = useQueryClient()
  const [draft, setDraft] = useState<SharedDefinition | null>(null)
  const [source, setSource] = useState<number | null>(null)
  const [conflict, setConflict] = useState<{ latest: SharedDefinition; draftBefore: Array<number | undefined>; latestAfter: Array<number | undefined> } | null>(null)
  const current = draft ?? definition
  const [search, setSearch] = useState('')
  const candidates = useQuery({
    queryKey: queryKeys.customCBLs.issueSearch(search), queryFn: () => customCBLApi.searchIssues(search), enabled: search.length >= 2,
  })
  const labels = new Map(sharedRows(definition, list).map(row => [row.entry.id, row.label]))
  const preview = useQuery({
    queryKey: queryKeys.customCBLs.replacementPreview(list.id, source ?? 0),
    queryFn: () => customCBLApi.replacementPreview(list.id, { source_list_id: source ?? 0, series_decisions: {}, entry_decisions: {} }),
    enabled: Boolean(source), staleTime: 0, gcTime: 0,
  })
  const save = useMutation({
    mutationFn: async () => {
      const draftIds = issueIds(current.entries)
      try {
        return await customCBLApi.editDefinition(current.id, {
          expected_revision: current.revision, name: current.name, description: current.description, mode: current.mode,
          entries: current.entries === definition.entries ? undefined : current.entries.map(({ issue_id, external_issue_identity_id, gate, is_checkpoint, checkpoint_target_issue_ids }) =>
            ({ issue_id, external_issue_identity_id, gate, is_checkpoint, checkpoint_target_issue_ids })),
        })
      } catch (error) {
        if (getApiErrorStatus(error) === 409) {
          try {
            const latest = await customCBLApi.definition(definition.id)
            setConflict({ latest, draftBefore: draftIds, latestAfter: issueIds(latest.entries) })
          } catch {
            // Keep the 409 visible below; user can discard/reload.
          }
        }
        throw error
      }
    },
    onSuccess: () => {
      // Drop the stale draft at once so the saved status shows immediately;
      // the broad reader-progress refetch then reconciles in the background.
      setDraft(null)
      setSource(null)
      setConflict(null)
      void invalidateAfterReaderProgress(client)
    },
  })
  const status = getApiErrorStatus(save.error)
  const update = (changes: Partial<SharedDefinition>) => { setDraft({ ...current, ...changes }); setConflict(null); save.reset() }
  const edit = (index: number, changes: Partial<Entry>) => update({ entries: current.entries.map((item, i) => index === i ? { ...item, ...changes } : item) })
  const renumber = (entries: Entry[]) => entries.map((entry, position) => ({ ...entry, position }))
  const move = (index: number, to: number) => {
    const entries = [...current.entries]
    entries.splice(to, 0, ...entries.splice(index, 1))
    update({ entries: renumber(entries) })
  }
  const conflictRows = conflict ? diffIssueIds(conflict.draftBefore, conflict.latestAfter) : []
  return <fieldset disabled={save.isPending} className="space-y-3">
    <legend className="font-bold">Edit for all adopters</legend>
    <div className="flex flex-wrap gap-2">
      <label>Name <input className={field} aria-label="Name" maxLength={200} value={current.name} onChange={e => update({ name: e.target.value })} /></label>
      <label>Description <textarea className={field} aria-label="Description" value={current.description ?? ''} onChange={e => update({ description: e.target.value })} /></label>
      <label>Mode <select className={field} aria-label="Mode" value={current.mode} onChange={e => update({ mode: e.target.value })}><option value="strict">Strict</option><option value="loose">Loose</option></select></label>
    </div>
    {current.entries.map((item, index) => <div key={item.id} className="flex flex-wrap items-center gap-2">
      {labels.get(item.id) ?? `Issue ${item.issue_id}`}
      <button className={action} disabled={!index} onClick={() => move(index, index - 1)}>Move up</button>
      <button className={action} disabled={index === current.entries.length - 1} onClick={() => move(index, index + 1)}>Move down</button>
      <button className={action} disabled={current.entries.length === 1} onClick={() => update({ entries: renumber(current.entries.filter(entry => entry.id !== item.id).map(entry => ({ ...entry, checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids.filter(id => id !== item.issue_id) }))) })}>Remove entry</button>
      <label>Gate <select className={field} value={item.gate} onChange={e => edit(index, { gate: e.target.value })}>
        <option value="none">None</option><option value="hold">Hold</option><option value="after_previous">After previous</option>
      </select></label>
      <label><input type="checkbox" checked={item.is_checkpoint} onChange={e => edit(index, { is_checkpoint: e.target.checked, checkpoint_target_issue_ids: [] })} /> Checkpoint</label>
      {item.is_checkpoint && <select multiple className={field} aria-label="Checkpoint targets" value={item.checkpoint_target_issue_ids.map(String)} onChange={e => edit(index, { checkpoint_target_issue_ids: Array.from(e.target.selectedOptions, option => Number(option.value)) })}>
        {current.entries.map(target => target.issue_id && target.id !== item.id && <option key={target.id} value={target.issue_id}>{labels.get(target.id) ?? target.issue_id}</option>)}
      </select>}
    </div>)}
    <label>Find issues to add <input className={field} value={search} onChange={e => setSearch(e.target.value)} /></label>
    {candidates.data?.map(issue => <button key={issue.issue_id} className={action} disabled={current.entries.some(entry => entry.issue_id === issue.issue_id)} onClick={() => {
      update({ entries: [...current.entries, { id: -issue.issue_id, issue_id: issue.issue_id, position: current.entries.length, gate: 'none', is_checkpoint: false, checkpoint_target_issue_ids: [] }] })
      setSearch('')
    }}>Add {issue.series_name} #{issue.issue_number}</button>)}
    {definition.source_cbl_source_list_id && <button className={action} onClick={() => setSource(definition.source_cbl_source_list_id ?? null)}>Preview replacement from linked source</button>}
    {preview.isError && <p role="alert">Unable to preview replacement.</p>}
    {preview.data && <div><p>Replace shared order for all adopters. {preview.data.unresolved_count} unresolved; {preview.data.omitted_manual_issue_ids.length} manual entries omitted.</p>
      {preview.data.after.map(item => <p key={item.issue_id}>{item.series_name} #{item.issue_number}</p>)}
      <button className={action} disabled={!!preview.data.unresolved_count || !preview.data.after.length} onClick={() => {
        if (preview.data) update({ entries: fromSource(preview.data, definition, list) })
      }}>Use reviewed order</button></div>}
    <button className={action} disabled={!draft || !current.name.trim() || Boolean(conflict)} onClick={() => save.mutate()}>Save shared definition</button>
    {save.isSuccess && !draft && <p role="status">Shared definition saved.</p>}
    {save.isError && status === 409 && conflict && <div role="alert" className="space-y-2 border border-[var(--theme-border)] p-2">
      <p>The definition changed since you loaded it. Review the exact issue-ID before/after and predecessor diff before reapplying your draft.</p>
      <p>Before (your draft issue IDs): {conflict.draftBefore.map(id => id ?? 'none').join(', ') || 'none'}</p>
      <p>After (latest shared issue IDs): {conflict.latestAfter.map(id => id ?? 'none').join(', ') || 'none'}</p>
      <p className="font-bold">Predecessor diff (issue IDs)</p>
      <ul aria-label="Predecessor diff">{conflictRows.length ? conflictRows.map(row => <li key={row.position}>Position {row.position}: before issue ID {String(row.before)} → after issue ID {String(row.after)}</li>) : <li>No issue-ID order changes; other shared fields changed.</li>}</ul>
      <p>Your draft is kept. Review the changes above, then give fresh consent to reapply against the latest revision.</p>
      <button className={action} onClick={() => { setDraft({ ...current, revision: conflict.latest.revision }); setConflict(null); save.reset() }}>I reviewed the diff and consent to reapply</button>
    </div>}
    {save.isError && status === 409 && !conflict && <p role="alert">The definition changed. Reload before reapplying your edits.</p>}
    {save.isError && status === 403 && <p role="alert">You do not have permission to edit this shared definition.</p>}
    {save.isError && status !== 403 && status !== 409 && <p role="alert">Unable to save the shared definition.</p>}
    {draft && <button className={action} onClick={() => {
      // Drop the stale draft at once, then refresh only this definition.
      setDraft(null)
      setConflict(null)
      save.reset()
      void refreshSharedDefinition(client, definition.id)
    }}>Discard edits and reload</button>}
  </fieldset>
}

export function SharedEditor({ shared, list, disabled }: { shared: ReturnType<typeof useSharedList>; list: CustomCBL; disabled: boolean }) {
  const [reading, setReading] = useState(false)
  const definition = shared.definition
  if (shared.failed) return <button className={action} onClick={() => void shared.reload()}>Retry shared definition</button>
  if (!definition || definition.my_custom_cbl_list_id !== list.id) return <p>Loading shared definition…</p>
  return <fieldset className="space-y-4" disabled={disabled}>
    <SharedOrder definition={definition} list={list} />
    {definition.is_authority ? <AuthoredFields definition={definition} list={list} /> : <p>Only the author can edit this shared definition or replace its order.</p>}
    <PersonalControls list={list} />
    <button className={action} onClick={() => setReading(!reading)}>{reading ? 'Close reader' : 'Open reader'}</button>
    {reading && <ReadingListReader listId={list.id} showSharedOrder={false} />}
  </fieldset>
}
