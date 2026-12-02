#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
# Run on the Lenovo with an already authorized Docker-host SSH account.
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
archive="$script_dir/ytmusic-free-v1.2.3.tar.gz"
digest=229359d760ac7f86b5499a036062ac64339f98f5cbe8db84abaeffe58da37f66
printf '%s  %s\n' "$digest" "$archive" | sha256sum -c --status || exit 69

command -v ssh >/dev/null || exit 69
if [ "${1-}" = --check-local ]; then
    command -v ssh-keygen >/dev/null || exit 69
    exit 0
fi

if [ "$#" -ne 2 ]; then
    printf '%s\n' "Usage: $0 SSH_DESTINATION MUSIC_ASSISTANT_CONTAINER" >&2
    exit 64
fi
destination=$1
container=$2
case "$container" in
    ''|*[!A-Za-z0-9_.-]*|-*) exit 64 ;;
esac
case "$destination" in
    ''|*[!A-Za-z0-9_.:@-]*|-*) exit 64 ;;
esac

# The worker runs from this file. Only the bounded provider archive goes into
# the target container. SSH uses the installation owner's host keys and account.
remote=$(cat <<'REMOTE'
set -eu
container=$1
docker() {
    if [ "$(id -u)" -eq 0 ]; then command docker "$@"; else sudo -n docker "$@"; fi
}
case "$container" in
    app_*) set -- "$1" "$2" "${3-}" "addon_${container#app_}" ;;
    addon_*) set -- "$1" "$2" "${3-}" "app_${container#addon_}" ;;
esac
chosen=
for candidate in "$container" "${4-}"; do
    [ -n "$candidate" ] || continue
    app="$(docker inspect --type container -f "{{.State.Running}} {{.Config.Image}} {{.Id}}" "$candidate" 2>/dev/null)" || continue
    case "$app" in
        "true ghcr.io/music-assistant/"*)
            [ -z "$chosen" ] || exit 65
            chosen=${app##* }
            case "$chosen" in ""|*[!a-f0-9]*) exit 65 ;; esac
            [ "${#chosen}" -eq 64 ] || exit 65
            ;;
    esac
done
[ -n "$chosen" ] || exit 65
container=$chosen
purelib="$(docker exec "$container" /app/venv/bin/python -c "import sysconfig; print(sysconfig.get_path(\"purelib\"))")" || exit 65
case "$purelib" in /app/venv/lib/python*/site-packages) ;; *) exit 65 ;; esac
if [ "${3-}" = 1 ]; then exit 0; fi
providers="$purelib/music_assistant/providers"
entry="$providers/ytmusic_free"
if docker exec "$container" /bin/sh -c "test -s \"\$1/manifest.json\" && test -s \"\$1/__init__.py\"" check "$entry"; then
    cat >/dev/null
    exit 0
fi

scratch="$(mktemp -d)"
stage=
cleanup() {
    if [ -n "$stage" ]; then docker exec "$container" rm -rf -- "$stage" || true; fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT
trap "exit 1" HUP INT TERM
cat > "$scratch/release.tar.gz"
printf "%s  %s\n" "$2" "$scratch/release.tar.gz" | sha256sum -c --status
subdir=ytmusic-free-provider-1.2.3/ytmusic_free
tar -xzf "$scratch/release.tar.gz" -C "$scratch" "$subdir"
stage="$(docker exec "$container" mktemp -d "$providers/.alfred-ytmusic.XXXXXX")"
case "$stage" in "$providers"/.alfred-ytmusic.*) ;; *) stage=; exit 1 ;; esac
docker cp "$scratch/$subdir" "$container:$stage/"
if ! docker exec "$container" /app/venv/bin/python -c "import os, sys; os.rename(sys.argv[1], sys.argv[2])" "$stage/ytmusic_free" "$entry"; then
    # Another installer may already have published a complete copy.
    docker exec "$container" /bin/sh -c "test -s \"\$1/manifest.json\" && test -s \"\$1/__init__.py\"" check "$entry"
    exit 0
fi
docker exec "$container" rmdir -- "$stage"
stage=
docker restart "$container" >/dev/null
printf "%s\n" "Installed YouTube Music (Free) v1.2.3"
REMOTE
)
set -- -T -o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=5 \
    -o ServerAliveInterval=5 -o ServerAliveCountMax=2
if [ -n "${ALFRED_MA_SSH_KEY-}" ] && [ -n "${ALFRED_MA_KNOWN_HOSTS-}" ]; then
    known_hosts=$(printf '%s\n' "$ALFRED_MA_KNOWN_HOSTS" | sed 's/[\\"]/\\&/g')
    set -- "$@" -F /dev/null -o IdentitiesOnly=yes -o GlobalKnownHostsFile=/dev/null \
        -o "UserKnownHostsFile=\"$known_hosts\"" -i "${ALFRED_MA_SSH_KEY}" \
        -p "${ALFRED_MA_SSH_PORT:-22}"
fi
check_only=0
if [ "${ALFRED_MA_CHECK_ONLY-}" = 1 ]; then check_only=1; fi
if [ "$check_only" = 1 ]; then
    exec ssh "$@" -- "$destination" "/bin/sh -c '$remote' restore '$container' '$digest' 1" </dev/null
fi
exec ssh "$@" -- "$destination" \
    "/bin/sh -c '$remote' restore '$container' '$digest'" < "$archive"
