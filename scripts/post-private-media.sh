#!/usr/bin/env bash
# Publish a file as a private Rostra media event and a private post that names
# the file and embeds the media, using the Web UI REST API (/api/...).
#
# Usage:
#   ./scripts/post-private-media.sh <file> [base_url] [mime]
#
# Reads the 24-word BIP39 secret from ~/.ssh/rostra_secret (override with
# ROSTRA_SECRET_FILE). If ~/.ssh/rostra_id (or ROSTRA_ID_FILE) exists, its
# public ID is checked against the secret before uploading.
# Environment: ROSTRA_BASE can supply the default base URL
# (default: http://[::1]:3377).
set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 3 ]; then
  echo "usage: $0 <file> [base_url] [mime]" >&2
  exit 2
fi

FILE=$1
BASE=${2:-${ROSTRA_BASE:-http://[::1]:3377}}
BASE=${BASE%/}
MIME=${3:-}

SECRET_FILE=${ROSTRA_SECRET_FILE:-$HOME/.ssh/rostra_secret}
ID_FILE=${ROSTRA_ID_FILE:-$HOME/.ssh/rostra_id}

[ -f "$SECRET_FILE" ] || { echo "error: secret file not found: $SECRET_FILE" >&2; exit 1; }
[ -r "$SECRET_FILE" ] || { echo "error: secret file not readable: $SECRET_FILE" >&2; exit 1; }
SECRET=$(tr -s '[:space:]' ' ' < "$SECRET_FILE" | sed -e 's/^ *//' -e 's/ *$//')

[ -f "$FILE" ] || { echo "error: file not found: $FILE" >&2; exit 1; }
[ -r "$FILE" ] || { echo "error: file not readable: $FILE" >&2; exit 1; }
[ "$(wc -w <<<"$SECRET" | tr -d ' ')" -eq 24 ] || {
  echo "error: $SECRET_FILE must contain a 24-word BIP39 mnemonic" >&2
  exit 1
}

EXPECTED_ID=""
if [ -f "$ID_FILE" ]; then
  EXPECTED_ID=$(tr -s '[:space:]' ' ' < "$ID_FILE" | sed -e 's/^ *//' -e 's/ *$//')
  [ -n "$EXPECTED_ID" ] || { echo "error: $ID_FILE is empty" >&2; exit 1; }
fi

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
HELPER_ARGS=("$BASE" "$FILE" "$MIME")
if [ -n "$EXPECTED_ID" ]; then
  HELPER_ARGS+=("$EXPECTED_ID")
fi
printf '%s' "$SECRET" | cargo run --quiet --manifest-path "$REPO_ROOT/Cargo.toml" \
  -p rostra --example post_private_media -- "${HELPER_ARGS[@]}"
