#!/usr/bin/env bash
set -euo pipefail

has_program_changes() {
    local base=$1 head=$2
    git diff --name-only -z "$base" "$head" -- . \
        ':(exclude).github/**' ':(exclude)README.md' ':(exclude)docs/**' \
        ':(exclude)chit/**' ':(exclude)assets/**' ':(exclude).trivyignore.yaml' \
        ':(exclude)VERSION' | python3 -c 'import sys; sys.exit(not bool(sys.stdin.buffer.read()))'
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
    git cat-file -e "$1^{commit}"
    git cat-file -e "$2^{commit}"
    if has_program_changes "$1" "$2"; then
        echo 'program=true' >> "$GITHUB_OUTPUT"
    else
        echo 'program=false' >> "$GITHUB_OUTPUT"
    fi
fi
