#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
set -eu
cd "$(dirname "$0")"
if ! command -v python3 >/dev/null 2>&1; then
    echo 'Serve Python 3.11 o successivo. Su Debian/Ubuntu: sudo apt install python3'
    exit 1
fi
exec python3 install.py "$@"
