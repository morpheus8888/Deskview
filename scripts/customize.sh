#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Sourced only by the existing system image builder; never on a running device.
set -euo pipefail
: "${R:?}" "${INSTALLER_ROOT:?}" "${INSTALLER_SESSION:?}"
payload=$INSTALLER_ROOT/payload
step 'ThinkSmart complete portrait environment'
packages='python3-setuptools python3-wheel python3-websocket python3-bleak python3-zeroconf bluez libatomic1 avahi-utils libflac14 libvorbisfile3 libavformat61 libopusfile0 libsoxr0 liblirc-client0t64 libfaad2 libmad0 libmpg123-0'
simulation=$(in_chroot apt-get -s install --no-install-recommends $packages)
if echo "$simulation" | grep -q '^Remv '; then
    echo 'Refusing a package transaction that removes existing system components' >&2
    return 1
fi
# shellcheck disable=SC2086
in_chroot apt-get install -y -q --no-install-recommends $packages
for group in home-companion home-companion-brain home-companion-web; do
    in_chroot groupadd --system "$group"
    in_chroot useradd --system --gid "$group" --home-dir "/var/lib/$group" --no-create-home --shell /usr/sbin/nologin "$group"
done
in_chroot usermod -aG audio,video,input,tty,render,home-companion-brain,home-companion-web home-companion
mkdir -p "$R/opt/home-companion" "$R/opt/bt-proxy" "$R/opt/thinksmart-vision/models" "$R/etc/home-companion"
cp -a "$payload/app/opt/." "$R/opt/home-companion/"
cp -a "$payload/proxy/." "$R/opt/bt-proxy/"
in_chroot python3 -m venv --system-site-packages /opt/bt-proxy/venv
in_chroot /opt/bt-proxy/venv/bin/pip install --no-deps --no-build-isolation /opt/bt-proxy
cp -a "$INSTALLER_SESSION/models/." "$R/opt/home-companion/reflex/"
cp -a "$INSTALLER_SESSION/vision-models/." "$R/opt/thinksmart-vision/models/"
# Model preparation takes place inside a private (umask 077) PC session.
# These copies are public model data and must be readable by the service users.
chmod -R u=rwX,go=rX "$R/opt/home-companion/reflex" "$R/opt/thinksmart-vision/models"
install -m 0644 "$payload/helpers/requirements-vision.txt" "$R/opt/thinksmart-vision/requirements.txt"
in_chroot python3 -m venv /opt/thinksmart-vision/venv
in_chroot /opt/thinksmart-vision/venv/bin/pip install --only-binary=:all: --no-cache-dir -r /opt/thinksmart-vision/requirements.txt
install -m 0644 "$payload/helpers/vision_guard.py" "$R/opt/thinksmart-vision/vision_guard.py"
install -m 0755 "$payload/helpers/wifi.py" "$R/opt/home-companion/wifi.py"
install -D -m 0755 "$payload/app/opt/thinksmart-motion" "$R/usr/local/libexec/thinksmart-motion"
install -m 0644 "$payload/hardware/s5kc505a.ko" "$R/usr/lib/modules/7.1.3-msm8953/extra/s5kc505a.ko"
printf '%s\n' 'softdep s5kc505a pre: v4l2-cci v4l2-fwnode' > "$R/etc/modprobe.d/thinksmart-camera.conf"
install -m 0644 "$payload/hardware/camera.dtb" "$R/boot/apq8053-lenovo-cd-18781y.dtb"
install -m 0644 "$payload/hardware/camera.dtb" "$R/boot/dtbs/qcom/apq8053-lenovo-cd-18781y.dtb"
in_chroot depmod -a 7.1.3-msm8953
for name in home-companion home-companion-brain home-companion-web; do
    install -m 0644 "$payload/app/packaging/$name.service" "$R/etc/systemd/system/$name.service"
done
for name in thinksmart-motion.service thinksmart-vision.service home-companion-wifi.socket home-companion-wifi@.service; do
    install -m 0644 "$payload/helpers/$name" "$R/etc/systemd/system/$name"
done
sed -i 's|ExecStart=/usr/bin/python3 -B /opt/thinksmart-vision/vision_guard.py|ExecStart=/opt/thinksmart-vision/venv/bin/python -B /opt/thinksmart-vision/vision_guard.py|' "$R/etc/systemd/system/thinksmart-vision.service"
mkdir -p "$R/etc/systemd/system/thinksmart-motion.service.d"
install -m 0644 "$payload/helpers/30-vision-guard.conf" "$R/etc/systemd/system/thinksmart-motion.service.d/30-vision-guard.conf"
install -m 0644 "$payload/app/packaging/99-home-companion-backlight.rules" "$R/etc/udev/rules.d/99-home-companion-backlight.rules"
install -m 0644 "$payload/app/packaging/home-companion.nft" "$R/etc/nftables.d/home-companion.nft"
cat > "$R/etc/nftables.d/thinksmart-proxy.nft" <<'EOF'
ip saddr $LAN_V4 tcp dport 6053 accept comment "ThinkSmart ESPHome API"
ip6 saddr $LAN_V6 tcp dport 6053 accept comment "ThinkSmart ESPHome API IPv6"
EOF
python3 "$INSTALLER_ROOT/scripts/configure-root.py" "$R" "$INSTALLER_SESSION" "$payload"
in_chroot chown -R home-companion:home-companion /var/lib/home-companion
in_chroot chown root:home-companion /etc/home-companion/home-companion.toml /etc/home-companion/camera-url
in_chroot chown root:home-companion-brain /etc/home-companion/brain.toml
# The motion monitor uses a shared runtime socket with the existing body controls.
mkdir -p "$R/etc/systemd/system/home-companion.service.d"
cat > "$R/etc/systemd/system/home-companion.service.d/20-motion.conf" <<'EOF'
[Unit]
Wants=thinksmart-motion.service
After=thinksmart-motion.service
[Service]
RuntimeDirectoryMode=0750
EOF
# On a new installation diagnostics keep logs, never photographs.
mkdir -p "$R/etc/systemd/journald.conf.d" "$R/var/log/journal"
cat > "$R/etc/systemd/journald.conf.d/thinksmart.conf" <<'EOF'
[Journal]
Storage=persistent
SystemMaxUse=96M
MaxRetentionSec=7day
EOF
install -m 0755 "$INSTALLER_ROOT/scripts/ha-discovery.py" "$R/opt/home-companion/ha-discovery.py"
install -m 0644 "$INSTALLER_ROOT/scripts/thinksmart-discovery.service" "$R/etc/systemd/system/thinksmart-discovery.service"
in_chroot systemctl enable home-companion home-companion-brain home-companion-web home-companion-wifi.socket thinksmart-motion thinksmart-vision thinksmart-proxy thinksmart-discovery bluetooth
# Assert imports and shared-library closure now, before any flash can be authorized.
in_chroot python3 -c 'import websocket,bleak,zeroconf'
in_chroot /opt/thinksmart-vision/venv/bin/python -c 'import cv2,numpy; import sys; sys.path.insert(0,"/opt/thinksmart-vision"); from vision_guard import Detector; Detector("/opt/thinksmart-vision/models",0)'
for bin in home-companion home-companion-brain home-companion-reflex home-companion-web home-companion-camera squeezelite; do
    deps=$(in_chroot ldd "/opt/home-companion/$bin")
    if echo "$deps" | grep -q 'not found'; then
        echo "Missing runtime library for $bin" >&2
        return 1
    fi
done
in_chroot /opt/bt-proxy/venv/bin/python -c 'from bt_proxy.api_server import APIServer'
in_chroot /opt/home-companion/home-companion check-config --config /etc/home-companion/home-companion.toml
# Never start services or play test sounds in the image customization.
