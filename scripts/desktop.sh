#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
cd /usr/lib/thinksmart-installer || exit 1
./avvia.sh --private-dir /var/lib/thinksmart-installer/sessions "$@"
result=$?
printf '\nInvio per chiudere / Press Enter to close '
read -r _answer || :
exit "$result"
