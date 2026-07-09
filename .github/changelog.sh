#!/usr/bin/env bash
# Print the CHANGELOG.md section body for a version, e.g. `changelog.sh 0.1.0`.
# Prints nothing if there is no `## [<version>]` heading — callers treat that as fatal.
# Link-reference definitions ([0.1.0]: https://...) are dropped; they are footer
# plumbing, not release notes.
set -euo pipefail

version=${1:?usage: changelog.sh <version>}
changelog=$(dirname "$0")/../CHANGELOG.md

awk -v v="$version" '
  substr($0, 1, 3) == "## " {
    if (found) exit                                    # next release heading ends the section
    found = (substr($0, 4, length(v) + 2) == "[" v "]")
    next
  }
  found && $0 !~ /^\[[^]]+\]: / { print }
' "$changelog" |
  sed -e '/./,$!d' |                                   # strip leading blank lines
  awk 'NF{last=NR} {l[NR]=$0} END{for(i=1;i<=last;i++) print l[i]}'  # strip trailing blank lines
