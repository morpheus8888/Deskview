# ThinkSmart crash recording

The optional crash recorder is for Linux installations with systemd and Python 3.
It requires no connection to Home Assistant, account, network address, or extra
server. Enable it from the directory that contains the service and script:

```sh
sudo install -D -m 0755 crash-recorder.py /usr/local/libexec/thinksmart-crash-recorder.py
sudo install -D -m 0644 thinksmart-crash-recorder.service /etc/systemd/system/thinksmart-crash-recorder.service
sudo systemd-analyze verify /etc/systemd/system/thinksmart-crash-recorder.service
sudo systemctl enable --now thinksmart-crash-recorder.service
```

The service uses a root-only state directory `/var/lib/thinksmart-crash-recorder`.
It records `/dev/kmsg` messages with the kernel's original sequence and time,
annotates them with the Linux boot ID and monotonic boot time, and samples
available memory, thermal zones, resource pressure, and free disk space every
30 seconds. It syncs pending records about once a second. Its three rotating
segments take at most 6 MiB. A service restart can replay kernel messages still
in the ring buffer. Compare the boot ID and kernel sequence to identify a
duplicate. The final line of an interrupted write may be incomplete.

After a reset, use the boot IDs to distinguish system resets from application
restarts and join the recorder with journald:

```sh
sudo journalctl --list-boots
sudo journalctl -b -1 -k -o short-monotonic --no-pager
sudo journalctl -b -1 -u home-companion -g 'event=ha_startup|event=ha_setup' --no-pager
sudo tail -n 60 /var/lib/thinksmart-crash-recorder/trace.jsonl*
sudo ls -l /var/lib/systemd/pstore
```

The `recorder_started` record reports kernel stream availability and whether
Linux exposes a ramoops platform device. When `/dev/kmsg` is unavailable or
access is denied, the log records the error number and continues resource
sampling. This also supports systems without thermal or pressure data, where
those fields are empty or null. A crash before Linux can log, a hard lockup or
a power cut may leave only the last persisted activity. Kernel panic persistence
through pstore requires a platform backend configured by the OS and firmware.
This service requires no flash, bootloader or device-tree change.

To disable it, run `sudo systemctl disable --now thinksmart-crash-recorder.service`.
Saved traces remain available to an administrator. Run the local tests with
`PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -p test_crash_recorder.py`.
They cover rotation with two synthetic boots, an interrupted line and the
available and missing kernel stream paths. For a live check, add a uniquely
named test line via `/dev/kmsg` and verify the matching record and a resource
sample in the trace as root.

## Copy the kernel journal to another computer

The receiving Linux PC needs Python 3 and OpenSSH. Set up an SSH alias for
your own device with its verified host key and an account allowed to run
`journalctl -k`. Confirm that `ssh thinksmart-diagnostics journalctl -k -n 1`
returns a kernel entry. The name `thinksmart-diagnostics` in this example is
an alias chosen by the installer. A device with a changing address can use a
working mDNS name or a DHCP reservation.

```sh
install -d -m 700 "$HOME/.local/state/thinksmart-diagnostics"
python3 kernel-log-to-pc.py \
    --log-directory "$HOME/.local/state/thinksmart-diagnostics" thinksmart-diagnostics
```

Use `--ssh-config /path/to/private/ssh_config` for an isolated OpenSSH
configuration. Use a separate private log directory for each device or SSH
identity. The collector keeps the kernel journal in `kernel.log` and five
rotated files of about 1 MiB each. It keeps SSH diagnostics with the journal,
reconnects after transport and permissions failures, and requests the last
1,024 kernel entries of the current boot on each connection. The running
collector de-duplicates journal cursors within that window. Messages that
exceed the available backlog during a prolonged outage may be missed.

On a PC with a systemd user session, save the following as
`~/.config/systemd/user/thinksmart-kernel-log.service`. Replace the absolute
paths and the alias with your own, then run
`systemctl --user daemon-reload` and
`systemctl --user enable --now thinksmart-kernel-log.service`.

```ini
[Unit]
Description=Collect the ThinkSmart kernel journal on this PC

[Service]
ExecStart=/usr/bin/python3 "/absolute/path/kernel-log-to-pc.py" --log-directory "%h/.local/state/thinksmart-diagnostics" thinksmart-diagnostics
UMask=0077
Restart=on-failure
RestartSec=5s

[Install]
WantedBy=default.target
```

Collection runs while the PC and its user service are running. Use
`systemctl --user disable --now thinksmart-kernel-log.service` to stop and
disable the optional collector. Its files stay on the receiving PC.

## Preserve the kernel console across a Lenovo warm reboot

This option is for a mainline Linux ThinkSmart View booted by a build of
lk2nd that supports [`lk2nd.pass-ramoops`](https://github.com/msm8916-mainline/lk2nd/blob/main/Documentation/boot.md#lk2nd-cmdline-arguments).
Check that the installed kernel has `CONFIG_PSTORE_RAM` and that the active
device tree has a `reserved-memory` node. Use the device's existing backup
and recovery procedure before changing its boot configuration. Keep a copy
of the existing `/boot/extlinux/extlinux.conf` on the device and on the PC.

Append `lk2nd.pass-ramoops` to the existing `append` line of that file.
Preserve the other arguments and the single existing boot entry. The
bootloader chooses the reserved address and the console and dump sizes.
After a normal reboot, verify the reserved `ramoops` device and a
`pstore: Registered ramoops` line in `journalctl -k -b`. Read recovered
files from `/var/lib/systemd/pstore`, or from `/sys/fs/pstore` before
systemd archives them. If the option is unavailable on the installed
bootloader or kernel, keep the software recorder and use the PC collector.

Restoring the prior extlinux file and rebooting disables this option. The
memory must retain its contents over the reset for ramoops to recover evidence.
The console also depends on the kernel emitting a message before the reset.
Use a uniquely named console marker and a normal reboot to check retention
without triggering a panic. See the
[Linux ramoops documentation](https://docs.kernel.org/admin-guide/ramoops.html).
