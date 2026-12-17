# Deployed adoption recovery evidence (#7110)

Captured December 17, 2026 against the production alias
`https://comic-pile.vercel.app`. The alias health response reported revision
`d99d38cdfec7e00a9e5fa12051f42bc436b6fb4f`, which includes the merged
implementation from #7192, #7211, and #7215. No production database was
accessed directly; all checks used the authenticated HTTP API.

## Scenario

1. Registered a fresh test reader and signed in through the production auth
   API.
2. Read the adoption preview for shared source 46 (`[Boom!] Klaus`) and froze
   the commit payload, including the source content hash, revision SHA, and
   idempotency key `deployed-7110-1797469044`.
3. Sent the commit to `POST /api/v2/reading-lists/46/adoption-commits`. The
   response was `201 Created` with `custom_cbl_list_id: 1000191`,
   `list_version: 1`, and created positions `1..11`.
4. Replayed the exact frozen payload to simulate a response lost after the
   commit. The replay returned `201 Created` with a byte-identical JSON body
   and the same canonical list ID `1000191`.
5. Sent the same idempotency key with changed choices
   (`entry_decisions: {"8869": "exclude"}`). The server answered
   `409 Conflict` with `detail.code: "already_adopted"` and wrote nothing.
6. Listed the reader's Reading Lists: exactly one list, ID `1000191`, with
   `issue_count: 11`. Reading list detail returned 11 entries with 11 unique
   issue IDs and the source content hash and revision SHA matching the frozen
   payload.

## Observed result

| Check | Result |
| --- | --- |
| First commit | `201`, canonical list `1000191`, version `1`, 11 created positions |
| Exact frozen replay | `201`, identical body, same list `1000191` |
| Changed choices with same key | `409 already_adopted`, no write |
| Reader Reading Lists | one list (`1000191`), `issue_count: 11` |
| Reading List detail | 11 entries, 11 unique issue IDs |
| Duplicate comics | none observed |

The deployed behavior matches the local transaction and browser coverage in
`native/roll-service/tests/cbl_adoption_recovery_7110.rs`,
`frontend/src/unit/CblBrowserPage.adoptionRecovery.test.tsx`, and
`frontend/src/unit/CblBrowserPage.adoptionOutcomes.test.tsx`.
