#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Keep a bounded copy of a Linux device's kernel journal on this computer."""

import argparse
import collections
import json
import logging
from logging.handlers import RotatingFileHandler
import os
from pathlib import Path
import subprocess
import time

BACKLOG = 1024


def collect(command, log):
    cursors = collections.OrderedDict()
    while True:
        log.info("Connecting to the remote kernel journal")
        with subprocess.Popen(
            command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True, encoding="utf-8", errors="replace",
        ) as ssh:
            for line in ssh.stdout:
                line = line.rstrip("\n")
                try:
                    entry = json.loads(line)
                except ValueError:
                    log.warning("SSH or journalctl: %s", line)
                    continue
                cursor = entry.get("__CURSOR")
                if cursor and cursor in cursors:
                    continue
                if cursor:
                    cursors[cursor] = None
                    if len(cursors) > 2 * BACKLOG:
                        cursors.popitem(last=False)
                log.info("%s", line)
        log.warning("Kernel journal disconnected (exit %s). Retrying in 5 seconds.", ssh.returncode)
        time.sleep(5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ssh-config", type=Path, help="optional private OpenSSH client configuration")
    parser.add_argument("--log-directory", type=Path, required=True)
    parser.add_argument("target", help="OpenSSH host alias or user@host")
    args = parser.parse_args()

    os.umask(0o077)
    args.log_directory.mkdir(parents=True, exist_ok=True)
    if args.log_directory.stat().st_mode & 0o077:
        parser.error("log directory must be private (chmod 700)")
    handler = RotatingFileHandler(
        args.log_directory / "kernel.log", maxBytes=1024 * 1024, backupCount=5, encoding="utf-8",
    )
    logging.basicConfig(level=logging.INFO, handlers=[handler], format="%(asctime)s %(levelname)s %(message)s")

    command = ["ssh"]
    if args.ssh_config:
        command += ["-F", str(args.ssh_config)]
    command += [
        "-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
        "-o", "ConnectTimeout=8", "-o", "ServerAliveInterval=5",
        "-o", "ServerAliveCountMax=3", "--", args.target,
        f"journalctl -k --follow --lines={BACKLOG} --output=json --no-pager",
    ]
    collect(command, logging.getLogger("thinksmart-kernel-log"))


if __name__ == "__main__":
    main()
