# Native Wi-Fi settings helper

A socket-activated helper uses the existing NetworkManager and Python installation; no new runtime dependencies or permanent resident process. It accepts only scanning or joining a Wi-Fi SSID on wlan0 through a private Unix socket. NetworkManager retains connection profiles. Passwords travel through the socket and nmcli standard input, never command arguments, files, or application logs. A failed join attempts to reactivate the previous profile. The service has an 80-second lifetime bound. There is no router configuration, radio toggle, BSSID restriction, or profile deletion.

Install wifi.py under /opt/home-companion, install both units under /etc/systemd/system and enable --now home-companion-wifi.socket. The socket is accessible only to home-companion. Test with python3 -m unittest discover -s web/home-companion-wifi -p 'test_*.py'.

The connection flow follows the [NetworkManager nmcli manual](https://networkmanager.dev/docs/api/latest/nmcli.html). Automatic scanning merges access points by SSID, preserving the active one before signal strength. Enterprise networks require an existing system profile.
