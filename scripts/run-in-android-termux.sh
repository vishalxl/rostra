#!/data/data/com.termux/files/usr/bin/bash
set -e

DL=~/storage/downloads

# Colors (only when stdout is a terminal and NO_COLOR is not set)
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ]; then
  BOLD=$'\033[1m'
  DIM=$'\033[2m'
  RED=$'\033[31m'
  GREEN=$'\033[32m'
  YELLOW=$'\033[33m'
  CYAN=$'\033[36m'
  RESET=$'\033[0m'
else
  BOLD="" DIM="" RED="" GREEN="" YELLOW="" CYAN="" RESET=""
fi

usage() {
  cat <<EOF
${BOLD}${CYAN}Usage:${RESET} $(basename "$0") [OPTIONS]

${BOLD}Unpack and run the newest Rostra Android${RESET}
${BOLD}build from your Downloads folder.${RESET}

Run this ${BOLD}${YELLOW}AFTER${RESET} you have downloaded an
Android build artifact (from GitHub or
wherever you built it) into
${GREEN}~/storage/downloads${RESET}

It expects the artifact filename in the
GitHub-release style:
  ${GREEN}rostra-android-arm64-v8a-<commit-hash>.tar.gz${RESET}
If several match, the most recently
modified one is used.

${BOLD}${CYAN}Steps:${RESET}
  ${YELLOW}1.${RESET} Finds the newest matching archive in
     ${GREEN}~/storage/downloads${RESET}
  ${YELLOW}2.${RESET} Copies it to the current directory
  ${YELLOW}3.${RESET} Decompresses (${CYAN}gunzip${RESET}), extracts (${CYAN}tar${RESET})
  ${YELLOW}4.${RESET} ${CYAN}cd${RESET} into ${GREEN}rostra-android-arm64-v8a/${RESET} and
     runs:
       ${DIM}ROSTRA_ASSETS_DIR=./assets${RESET}
       ${DIM}./rostra web-ui${RESET}

${BOLD}${CYAN}Options:${RESET}
  ${GREEN}-h, --help${RESET}    Show this help and exit

${BOLD}${CYAN}Notes:${RESET}
  - Run it from the folder where you want
    Rostra unpacked.
  - Needs ${GREEN}~/storage/downloads${RESET}. If missing,
    run '${CYAN}termux-setup-storage${RESET}' once.
  - ${YELLOW}Re-running overwrites${RESET} an old extracted
    copy with the newest build.
  - Invokes with lower log levels than normal
EOF
}
case "${1:-}" in
  -h|--help)
    usage
    exit 0
    ;;
  "")
    ;;
  *)
    echo "Unknown option: $1" >&2
    echo "Try '$(basename "$0") --help'" >&2
    exit 1
    ;;
esac

# Find and copy the newest matching archive
LATEST=$(ls -t "$DL"/rostra-android-arm64-v8a-*.tar.gz 2>/dev/null | head -n 1)
if [ -z "$LATEST" ]; then
  echo "No rostra-android-arm64-v8a-*.tar.gz found in $DL" >&2
  exit 1
fi
echo "Using: $LATEST"
cp "$LATEST" ./
FILE=$(basename "$LATEST")

# Decompress (-f overwrites a leftover .tar from a previous run)
gunzip -f "$FILE"

# Extract
tar xvf "${FILE%.gz}"

# Run the web UI
cd rostra-android-arm64-v8a
echo "Running with lower log level:  mainline at error and dht logs are off" 
RUST_LOG="info,mainline=error,pkarr::client::backend::dht=off" ROSTRA_ASSETS_DIR=./assets ./rostra web-ui

