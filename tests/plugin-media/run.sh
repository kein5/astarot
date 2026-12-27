#!/bin/sh
# Linux x86-64 only. Requires rustc, a static C runtime, Landlock ABI >= 3,
# Linux headers and libseccomp development files. Use only the supplied fixture.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cc -Wall -Wextra -Werror restrict.c -lseccomp -o "$work/restrict"
cc -Wall -Wextra -Werror -static fixture.c -o "$work/fixture"
rustc --edition 2024 probe.rs -o "$work/probe"
printf control > "$work/private"
(cd "$work" && timeout -k 2s 10s ./probe)
