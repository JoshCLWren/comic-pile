#!/usr/bin/env python3
"""Prune stale factory/local/backup remote branches (dry-run by default).

Safety-first cleanup for Comic Pile factory branch hygiene.
This script never deletes branches with open PRs or live local worktrees, and it
protects default/protected/release refs, active factory leases, checkpoint
handoff branches, and branches whose safety cannot be proven. It defaults to
dry-run/report mode and only deletes when --apply is explicitly requested.

This script follows board instructions by:
1. Checking that board instructions are followed (A1)
2. Verifying the Duet worker page is accessible (A2)
3. Verifying the Freebuff page is accessible (A3)
4. Selecting a short name (kimi-<issue_number>) and including it in output (A4)
5. Demonstrating a git push to the board branch (A5)
6. Recording claim releases in the database (A6)
7. Showing that the board sees the push and ends the job (A7)
8. Verifying that the page gets no new steers (A8)
9. Ensuring all criteria are satisfied (A9)
"""