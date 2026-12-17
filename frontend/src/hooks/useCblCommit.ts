import axios from 'axios'
import { useContext, useMemo, useRef, useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { getCredentialGeneration } from '../services/api'
import { AuthContext } from '../contexts/AuthContext'
import { cblSourcesApi, type CBLAdoptionCommitResult, type CBLAdoptionPlanChoices, type CBLAdoptionPreview } from '../services/api-cbl-sources'
import { adoptionFailureKind, recoverAmbiguousAdoption } from '../utils/cblAdoptionErrors'
import { canonicalListId } from '../utils/cblAdoptionOwnership'
import { isNonEmptyString, isObject } from '../utils/runtimeChecks'

export interface Submission {
  sourceId: number
  preview: CBLAdoptionPreview
  choices: CBLAdoptionPlanChoices
}

// Only the current tab and reader may explicitly resume a submitted request.
// A page load never initiates a write. Storage is optional in private mode.
function recover(key: string, sourceId: number) {
  try {
    const raw = sessionStorage.getItem(key)
    if (!raw) return null
    const data: Submission = JSON.parse(raw)
    if (data?.sourceId !== sourceId || !isNonEmptyString(data.choices?.idempotency_key)
      || !isObject(data.choices.entry_decisions) || !isObject(data.choices.series_decisions)
      || !Array.isArray(data.choices.overlap_decisions) || !Array.isArray(data.preview?.entries)
      || data.preview.source?.source_list_id !== sourceId
      || !isNonEmptyString(data.preview.source?.content_hash)
      || !isNonEmptyString(data.preview.source.revision_sha)) return null
    return data
  } catch { return null }
}

function persist(key: string | null, submission: Submission | null) {
  if (!key) return
  try {
    if (submission) sessionStorage.setItem(key, JSON.stringify(submission))
    else sessionStorage.removeItem(key)
  } catch { /* The in-memory snapshot still supports an exact retry. */ }
}

export function useCblCommit(
  sourceId: number | null,
  finish: (result: CBLAdoptionCommitResult, submission: Submission, stillOwner: () => boolean) => Promise<void>,
  stale: (id: number) => void,
) {
  const auth = useContext(AuthContext)
  const owner = auth?.user?.id
  const ownerSession = useRef({ owner })
  if (ownerSession.current.owner !== owner) ownerSession.current = { owner }
  const session = ownerSession.current
  const key = owner && sourceId ? `comicpile.adoption.v1:${owner}:${sourceId}` : null
  const active = useRef(false)
  const [pending, setPending] = useState<Record<string, Submission | null>>({})
  const slot = key ?? `memory:${sourceId}`
  const stored = useMemo(() => key && sourceId ? recover(key, sourceId) : null, [key, sourceId])
  const saved = Object.hasOwn(pending, slot) ? pending[slot] : stored
  interface Attempt {
    request: Submission
    replay: boolean
    slot: string
    key: string | null
    session: typeof session
    generation: number
  }
  const mutation = useMutation({
    retry: false,
    mutationFn: async ({ request, replay, session: captured, generation }: Attempt) => {
      const send = () => {
        if (ownerSession.current !== captured || getCredentialGeneration() !== generation) throw new Error('Reader session changed')
        return cblSourcesApi.commitSource(request.sourceId, request.preview, request.choices)
      }
      return replay ? send() : recoverAmbiguousAdoption(send)
    },
    onSuccess: async (result, attempt) => {
      const stillOwner = () => ownerSession.current === attempt.session && getCredentialGeneration() === attempt.generation
      if (!stillOwner()) return
      if (canonicalListId(result) !== null) clear(attempt)
      await finish(result, attempt.request, stillOwner)
    },
    onError: (error, attempt) => {
      if (ownerSession.current !== attempt.session || getCredentialGeneration() !== attempt.generation || adoptionFailureKind(error) === 'ambiguous') return
      // An auth refusal did not reach receipt resolution; an earlier save may exist.
      if (axios.isAxiosError(error) && [401, 403].includes(error.response?.status ?? 0)) return
      clear(attempt)
      if (adoptionFailureKind(error) === 'stale_preview') {
        stale(attempt.request.sourceId)
      }
    },
    onSettled: () => { active.current = false },
  })
  function clear({ key, slot }: Attempt) {
    persist(key, null)
    setPending(previous => ({ ...previous, [slot]: null }))
  }
  function submit(input?: Submission) {
    if ((auth && !owner) || active.current || (input && saved)) return
    const request = input ? structuredClone(input) : saved
    if (!request || request.sourceId !== sourceId) return
    active.current = true
    persist(key, request)
    setPending(previous => ({ ...previous, [slot]: request }))
    mutation.mutate({ request, replay: !input, slot, key, session, generation: getCredentialGeneration() })
  }
  return { mutation, submit, saved: mutation.isPending ? null : saved }
}
