#!/usr/bin/env bash
# Runs the runtime example from its Bazel runfiles path.
set -euo pipefail

if [[ -n "${RUNFILES_DIR:-}" && -f "${RUNFILES_DIR}/bazel_tools/tools/bash/runfiles/runfiles.bash" ]]; then
    # shellcheck disable=SC1091
    source "${RUNFILES_DIR}/bazel_tools/tools/bash/runfiles/runfiles.bash"
elif [[ -f "$0.runfiles/bazel_tools/tools/bash/runfiles/runfiles.bash" ]]; then
    # shellcheck disable=SC1091
    source "$0.runfiles/bazel_tools/tools/bash/runfiles/runfiles.bash"
else
    echo "bazel runfiles library is missing" >&2
    exit 1
fi

exec "$(rlocation "$1")"
