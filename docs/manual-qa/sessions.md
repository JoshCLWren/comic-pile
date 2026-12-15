# Reading sessions

**Status: Session page retired ([#5886](https://github.com/JoshCLWren/comic-pile/issues/5886)).** The owner directive of 2026-11-27 removes sessions, including the v2 read-only session views: `/sessions/:id`, its History links and the `GET /api/v2/readingSessions` reads are gone. Recorded activity is checked on History (`GET /api/v2/activity`). The scenarios below are kept as history.

**Entry (historical):** `/sessions/:id` from History or other session navigation.

**Owner rulings:** the automatic current-session lifecycle and Restore Session Start are retired ([#4405](https://github.com/JoshCLWren/comic-pile/issues/4405), [#4343](https://github.com/JoshCLWren/comic-pile/issues/4343)); durable reading-history `ReadingSession` identities remain server-side as storage, the read-only details/snapshots reads are retired (#5886), and exact issue-create correction uses the sessionless `POST /api/v2/undo/snapshots/{snapshot_id}/restore` (#3230) while the legacy session path awaits #5886. There is no client session-initialization endpoint: `POST /api/v2/readingSessions` is simply unregistered and returns the Rust JSON 404 (#4299); a Roll write that needs a session initializes one server-side (#6497).

**Amended 2026-11-18:** Roll is sessionless per [#4405](https://github.com/JoshCLWren/comic-pile/issues/4405) (no six-hour timer, session row lifecycle or automatic session resets). At that date the detail page remained as an event-derived view of recorded activity (since removed by #5886, see the status note above); `GET /api/v1/sessions/current/` and Restore Session Start were retired by owner directive on #4343 / [#5442](https://github.com/JoshCLWren/comic-pile/pull/5442).

**Recorded implementation discrepancy:** current native code still creates six-hour server sessions and stores pending selection in PostgreSQL. That behavior does not satisfy the sessionless/browser-owned contract above and remains owning product work; do not rewrite the expected scenarios to match it.

## MQA-SESSION-001: Session details match recorded events

**Test:** Roll, rate, and snooze in one QA session, then open details.

**Expected:** Correct events appear in order in the proper session without mixing another session's activity. The timeline includes snoozes and ratings, consistent with History (see [#5387](https://github.com/JoshCLWren/comic-pile/issues/5387)).

## MQA-SESSION-002: Session boundary keeps durable progress

**Status: Automatic lifecycle retired (2026-11-18)** -- owner decision [#4405](https://github.com/JoshCLWren/comic-pile/issues/4405): no inactivity/six-hour boundary or automatic resets. Durable `ReadingSession` history, details, snapshots, and read/rating progress remain and are covered by MQA-HISTORY-001 and MQA-HISTORY-004.

**Original expectation (historical):** Session identity/boundaries behave as configured while persistent read and rating history survives.

## MQA-SESSION-003: Pending selection resumes honestly

**Test:** Leave a QA selection unresolved, return to the app and resolve it.

**Expected:** The pending choice isn't replaced or silently rated; subsequent history is accurate. Per #4405 (UPDATE 2026-11-18) the pending selection is browser-owned: it survives reload and syncs across tabs of the same signed-in reader, clears only after successfully rating/reading that same issue, a successful explicit Cancel Roll (MQA-ROLL-008), or Reset Dice, is kept on failed requests, and never leaks to another account on the same browser.

## MQA-SESSION-004: Restore Session Start is gone; Undo Latest remains

**Status: Retired (2026-11-18) for Restore Session Start** -- owner directive on [#4343](https://github.com/JoshCLWren/comic-pile/issues/4343), implemented in #5442: restoring a session-start snapshot conflicts with the event-based activity, rating-correction and Reset Dice model.

**Test:** Open a QA session detail page.

**Expected:** No Restore Start action or confirmation exists. Undo Latest and the event timeline (including historical undo/restore events) remain; rating correction goes through the issue rating edit. Reading history is preserved.
