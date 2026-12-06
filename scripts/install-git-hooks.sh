#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
if [ ! -e .git ]; then
    exit 0
fi

hooks_path=scripts/git-hooks
if current_path=$(git config --get core.hooksPath); then
    if [ "$current_path" = "$hooks_path" ]; then
        exit 0
    fi
    printf 'Git hooks already use %s. Add scripts/git-hooks/pre-commit to that hook setup.\n' "$current_path" >&2
    exit 1
else
    status=$?
    [ "$status" -eq 1 ] || exit "$status"
fi

default_hooks=$(git rev-parse --git-path hooks)
for hook in "$default_hooks"/*; do
    case "$hook" in
        *.sample) continue ;;
    esac
    if [ -f "$hook" ] && [ -x "$hook" ]; then
        printf 'An active Git hook already exists at %s. Add scripts/git-hooks/pre-commit to that hook setup.\n' "$hook" >&2
        exit 1
    fi
done

git config --local core.hooksPath "$hooks_path"
