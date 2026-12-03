#!/usr/bin/env bash
# Install the out-of-band factory watchdog as a systemd user timer.
#
# Usage:
#   scripts/ops/install-factory-watchdog.sh [--enable-local-lane] [--disable]
#
# The timer runs scripts/ops/factory_watchdog.py every ten minutes. It only
# acts when the factory heartbeat is stale, so it stays idle in normal
# operation. Local-lane mode additionally starts one bounded OpenCode factory
# session when GitHub's dispatch API stays unavailable.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
unit_dir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
service_name="comic-pile-factory-watchdog.service"
timer_name="comic-pile-factory-watchdog.timer"
local_lane=""
mode="install"

while (($# > 0)); do
  case "$1" in
    --enable-local-lane) local_lane=" --local-lane" ;;
    --disable) mode="disable" ;;
    -h | --help)
      sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "unknown argument: $1" >&2
      exit 2
      ;;
  esac
  shift
done

if [[ "$mode" == "disable" ]]; then
  systemctl --user disable --now "$timer_name" 2>/dev/null || true
  rm -f "$unit_dir/$service_name" "$unit_dir/$timer_name"
  systemctl --user daemon-reload
  echo "removed $timer_name"
  exit 0
fi

python_bin="/usr/bin/python3"
if [[ ! -x "$python_bin" ]]; then
  python_bin="$(command -v python3)"
fi
opencode_dir="$(dirname "$(command -v opencode 2>/dev/null || echo /usr/bin/opencode)")"
service_path="$opencode_dir:/usr/local/bin:/usr/bin:/bin"
mkdir -p "$unit_dir"

cat > "$unit_dir/$service_name" <<EOF
[Unit]
Description=Comic Pile factory out-of-band watchdog
After=network-online.target

[Service]
Type=oneshot
WorkingDirectory=$repo_root
Environment=PATH=$service_path
ExecStart=$python_bin -u $repo_root/scripts/ops/factory_watchdog.py$local_lane
TimeoutStartSec=3900
Nice=10
EOF

cat > "$unit_dir/$timer_name" <<EOF
[Unit]
Description=Run the Comic Pile factory watchdog every ten minutes

[Timer]
OnBootSec=5min
OnUnitActiveSec=10min
AccuracySec=1min
Persistent=true

[Install]
WantedBy=timers.target
EOF

systemctl --user daemon-reload
systemctl --user enable --now "$timer_name"
systemctl --user list-timers "$timer_name" --no-pager
