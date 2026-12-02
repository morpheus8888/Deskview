#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera

"""Use the optional faster JS runtime with the bundled yt-dlp."""
import os
from pathlib import Path
import sys


def main():
    directory = Path(__file__).resolve().parent
    arguments = sys.argv[1:]
    node = directory / "node"
    if node.is_file() and "--js-runtimes" in arguments:
        runtime = arguments.index("--js-runtimes") + 1
        if runtime < len(arguments) and arguments[runtime].startswith("quickjs:"):
            arguments[runtime] = f"node:{node}"
    os.execv(sys.executable, [sys.executable, str(directory / "yt-dlp.pyz"), *arguments])


if __name__ == "__main__":
    main()
