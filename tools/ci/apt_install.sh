#!/usr/bin/env bash
# Install Ubuntu packages on a CI runner, updating the package lists first, in up to four attempts.
# The runner's package mirror sometimes cannot be resolved for a while, so a failed attempt waits
# 20, 40 and then 60 seconds before the next (APT_RETRY_DELAY changes the 20). The arguments are
# passed to the install as they are, options such as --no-install-recommends first.
set -euo pipefail

if [[ $# == 0 ]]; then
    echo 'usage: bash tools/ci/apt_install.sh [APT_GET_INSTALL_OPTION...] PACKAGE...' >&2
    exit 2
fi
delay="${APT_RETRY_DELAY:-20}"
for attempt in 1 2 3 4; do
    if sudo apt-get -o Acquire::Retries=3 update && sudo apt-get -o Acquire::Retries=3 install -y "$@"; then
        exit 0
    fi
    if [[ "$attempt" == 4 ]]; then
        echo "apt-get failed $attempt times; giving up." >&2
        exit 1
    fi
    sleep $((attempt * delay))
done
