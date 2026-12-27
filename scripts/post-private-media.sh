#!/usr/bin/env bash
# Publish a file as a private Rostra media event and a private post that names
# the file and embeds the media, using the Web UI REST API (/api/...).
#
# Usage:
#   ./scripts/post-private-media.sh "<24-word BIP39 secret>" <file> [base_url] [mime]
#
# Environment: ROSTRA_BASE can supply the default base URL
# (default: http://[::1]:3377). The secret is passed as an argv value, so it is
# visible in the local process list; prefer a trusted local machine.
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 4 ]; then
  echo "usage: $0 \"<24-word BIP39 secret>\" <file> [base_url] [mime]" >&2
  exit 2
fi

SECRET=$1
FILE=$2
BASE=${3:-${ROSTRA_BASE:-http://[::1]:3377}}
BASE=${BASE%/}
MIME=${4:-}

[ -f "$FILE" ] || { echo "error: file not found: $FILE" >&2; exit 1; }
[ -r "$FILE" ] || { echo "error: file not readable: $FILE" >&2; exit 1; }
[ "$(wc -w <<<"$SECRET" | tr -d ' ')" -eq 24 ] || {
  echo "error: expected a 24-word BIP39 mnemonic as the first argument" >&2
  exit 1
}

if [ -z "$MIME" ]; then
  if command -v file >/dev/null 2>&1; then
    MIME=$(file --mime-type -b "$FILE" 2>/dev/null || true)
  fi
  if [ -z "$MIME" ] || [ "$MIME" = "application/octet-stream" ]; then
    MIME=$(python3 -c \
      'import mimetypes, sys; print(mimetypes.guess_type(sys.argv[1])[0] or "application/octet-stream")' \
      "$FILE" 2>/dev/null || echo "application/octet-stream")
  fi
fi
MIME=${MIME%%;*}

REPO_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
exec cargo run --quiet --manifest-path "$REPO_ROOT/Cargo.toml" \
  -p rostra --example post_private_media -- "$BASE" "$SECRET" "$FILE" "$MIME"
