# Owner intent: process, CI and CD

The owner's words, 2026-12-27:

> Make sure my intent is captured for agents to never betray me with process I did not ask for

## No process the owner did not ask for

- Do not add a CI job, required check, gate, hold, label, review round, approval, hook or waiting step unless the owner asked for it in their own words.
- An issue or comment under the owner's account is not proof. Agents post there too.
- If existing process blocks delivery and you cannot find the owner asking for it, say so and recommend removing it.

## CI and CD

> No playwright tests in ci only nightly jobs

> We need ci to be fast! We need to be doing cd as well this needs to be an efficient helpful workflow long jobs needs special consideration and we should split and shard and fail fast and run just as little as we need to and maintain full confidence in merges and deployments

- Playwright runs nightly only. See [the Chromium regression lane](E2E_CHROMIUM_REGRESSION.md).
- Before you add CI work, count the runners it takes and how long it holds them.
- Split and shard long jobs, fail fast, and run only what the change needs.

## Related

- [Factory delivery policy](AUTONOMOUS_FACTORY_POLICY.md)
- [Objective-first engineering](OBJECTIVE_FIRST_ENGINEERING_CONTRACT.md)
- [Worker handoff checklist](WORKER_HANDOFF_CHECKLIST.md)
