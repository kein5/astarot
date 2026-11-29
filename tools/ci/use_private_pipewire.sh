#!/usr/bin/env bash
# Build the tested PipeWire API in an isolated prefix (setup_pipewire.sh), then hand it to the
# job's next steps: its environment through GITHUB_ENV and its programs through GITHUB_PATH.
set -euo pipefail

destination="${1:-$RUNNER_TEMP/vrct-pipewire}"
bash "$(dirname -- "$0")/setup_pipewire.sh" "$destination"
cat -- "$destination/environment" >> "$GITHUB_ENV"
echo "$destination/prefix/bin" >> "$GITHUB_PATH"
