#!/usr/bin/python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""One socket-activated Wi-Fi request; secrets never enter argv, files or logs."""
import json
import subprocess
import sys


def nm(args, secret=None, wait=15):
    return subprocess.run(["nmcli", "-c", "no", "-w", str(wait), *args],
                          input=secret, text=True, capture_output=True, timeout=wait + 5,
                          env={"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "LC_ALL": "C"})


def fields(line):
    result, current, escaped = [], "", False
    for char in line:
        if escaped:
            current += char
            escaped = False
        elif char == "\\":
            escaped = True
        elif char == ":":
            result.append(current)
            current = ""
        else:
            current += char
    result.append(current)
    return result


def scan():
    p = nm(["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "device", "wifi", "list",
            "ifname", "wlan0", "--rescan", "yes"])
    if p.returncode:
        return {"ok": False, "error": "scan"}
    rows = {}
    for line in p.stdout.splitlines():
        f = fields(line)
        if len(f) != 4 or not f[1] or not f[2].isdigit():
            continue
        row = dict(ssid=f[1], signal=int(f[2]), security=f[3], active=f[0] == "*")
        old = rows.get(f[1])
        if old is None or (row["active"], row["signal"]) > (old["active"], old["signal"]):
            rows[f[1]] = row
    return {"ok": True, "networks": sorted(rows.values(), key=lambda n: (-n["active"], -n["signal"], n["ssid"]))[:64]}


def connect(request):
    ssid, password = request.get("ssid"), request.get("password", "")
    if not isinstance(ssid, str) or not 1 <= len(ssid.encode()) <= 32:
        return {"ok": False, "error": "input"}
    if not isinstance(password, str) or len(password) > 64 or any(c in password for c in "\n\r\0"):
        return {"ok": False, "error": "input"}
    previous = nm(["-g", "GENERAL.CON-UUID", "device", "show", "wlan0"]).stdout.strip()
    try:
        p = nm(["--ask", "device", "wifi", "connect", ssid, "ifname", "wlan0"], password + "\n", wait=35)
        ok = p.returncode == 0
    except subprocess.TimeoutExpired:
        ok = False
    if ok:
        return {"ok": True, "connected": True}
    restored = False
    if previous and previous != "--":
        try:
            restored = nm(["connection", "up", "uuid", previous, "ifname", "wlan0"]).returncode == 0
        except subprocess.TimeoutExpired:
            pass
    return {"ok": False, "error": "connect", "restored": restored}


def serve():
    try:
        raw = sys.stdin.buffer.readline(16385)
        if len(raw) > 16384 or not raw.endswith(b"\n"):
            raise ValueError("invalid request")
        request = json.loads(raw)
        action = request.get("action")
        result = scan() if action == "scan" else connect(request) if action == "connect" else {"ok": False, "error": "input"}
    except Exception:
        result = {"ok": False, "error": "service"}
    print(json.dumps(result), flush=True)


if __name__ == "__main__":
    serve()
