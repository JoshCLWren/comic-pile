# Factory out-of-band watchdog

The factory has one actuator family: GitHub Actions. Worker sessions start from
`fixed-model-factory-dispatch.yml`, and the roster chain wakes itself with
`gh workflow run`. When GitHub's dispatch API or scheduler degrades, both paths
stop together and the factory goes dark even though the repository is healthy.

The watchdog is a workstation timer that does not depend on GitHub's scheduler:

- `scripts/ops/factory_watchdog.py` reads the factory heartbeat from the
  Actions API.
- If a factory run is in flight, or one succeeded within the staleness window
  (35 minutes by default), it exits without changing anything.
- If the heartbeat is stale, it retries a roster dispatch with exponential
  backoff for a bounded budget.
- After a dispatch is accepted, it waits for a `Fixed Model Factory Dispatcher`
  run to appear and treats `startup_failure` as a failed recovery, because an
  accepted dispatch is not proof that the run started.
- If dispatch keeps failing and local-lane mode is enabled, it starts exactly
  one bounded local OpenCode session that follows
  `prompts/factory-local-lane.md`.

A `flock` guard makes overlapping timer runs harmless, and the local lane stops
after one issue.

## Install

```bash
# heartbeat detection + dispatch retries only
scripts/ops/install-factory-watchdog.sh

# also start one local OpenCode session when GitHub dispatch stays unavailable
scripts/ops/install-factory-watchdog.sh --enable-local-lane

# remove the timer
scripts/ops/install-factory-watchdog.sh --disable
```

The installer writes `comic-pile-factory-watchdog.service` and
`comic-pile-factory-watchdog.timer` into
`${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user`, runs `daemon-reload`, and
enables the timer. The timer fires five minutes after boot and then every ten
minutes.

## Manual use

```bash
# classify the heartbeat only
python3 scripts/ops/factory_watchdog.py

# show what recovery would do without changing anything
python3 scripts/ops/factory_watchdog.py --dry-run

# one recovery pass that may start a local session
python3 scripts/ops/factory_watchdog.py --local-lane
```

Useful flags: `--stale-minutes`, `--retry-seconds`, `--local-model`,
`--local-timeout-seconds`, and `--repo`.

## Safety boundaries

- The watchdog never claims work itself. The local lane follows the normal
  local factory protocol: atomic label claim with `factory:local` and
  `via:local/<model>`, a private worktree, targeted gates, exact-head review,
  and a gated merge. Remote workers ignore `factory:local` work.
- The local lane runs in an archived OpenCode session with `--auto`; it is
  bounded by `--local-timeout-seconds` and stops after one issue.
- The timer is idle in normal operation: any in-flight factory run counts as a
  healthy heartbeat.
- Exit codes: `0` healthy or recovered, `2` heartbeat unreadable, `3` dispatch
  failed without local lane, `4` local lane returned non-zero.

## What this does not replace

This is a recovery net, not a second factory. The durable fixes belong in
[Rotisserie](https://github.com/JoshCLWren/rotisserie): retrying transient
dispatch failures inside the wake steps and treating wake failure as a recorded
handoff instead of failing the whole entry. The watchdog exists so a platform
outage does not strand the adopter until the next scheduled tick.
