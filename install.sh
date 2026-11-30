#!/bin/sh
# Build the .deb on your computer and install it on the CardputerZero over SSH.
# Usage: CARDPUTER_USER=<name> sh install.sh <cardputer address>
# Turn SSH on first: Gh0st Settings > SSH. You'll be asked for the device
# password (once for ssh, once for sudo).
set -e
cd "$(dirname "$0")"
HOST="${1:?usage: CARDPUTER_USER=<name> sh install.sh <cardputer address>}"
USER_AT="${CARDPUTER_USER:-pi}@$HOST"

# Stop here if the build fails, rather than copy nothing.
OUT=$(sh build-deb.sh) || exit 1
DEB=$(printf '%s\n' "$OUT" | tail -n 1)
echo "Built $DEB"

scp "$DEB" "$USER_AT:/tmp/planes-overhead.deb"
ssh -t "$USER_AT" 'sudo apt-get install -y --reinstall /tmp/planes-overhead.deb &&
  rm -f /tmp/planes-overhead.deb &&
  sudo rm -f /usr/local/bin/planes-overhead &&
  echo "Installed. Look for Planes Overhead on the home screen."'
