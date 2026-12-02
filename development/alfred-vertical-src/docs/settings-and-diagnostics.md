<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Settings, diagnostics and overview badges

This is a product-wide rule for every modification and integration. The binding instructions are in the workspace and application `AGENTS.md` files.

## One home for configuration

Persistent preferences live in **Settings**, outside diagnostic/test checklists and content lists. Settings must remain reachable when everything works: a user should not have to cause a failure to change a preference. Discovery, resource selection, account management and enable/disable controls use the same configuration controller regardless of how the user arrives.

A diagnostic page shows observations and check/retry actions. When an actual problem or unfinished configuration needs action, it can offer a contextual button into the relevant Settings page. The button disappears after recovery. It never embeds a duplicate editor. First-time setup can have a dedicated setup flow, but a checklist must not become a settings form.

Example: **Settings → Calendars** permanently manages the calendars selected for the connected server/account. If no calendars exist, a choice is missing or reading fails, the calendar diagnostic row and Reminders may offer a recovery shortcut. Once the selected calendar is healthy, these shortcuts disappear. A healthy calendar with zero appointments is valid and does not need a repair action. Saving an empty choice explicitly disables this optional feature and remains neutral.

**Settings → Frigate** contains address/QR discovery, video enablement, frame rate and buffer preferences. **More → Frigate** is read-only diagnostics, Check and Preview, plus a settings shortcut while attention is needed. **Settings → Home Assistant** owns account unlinking and links to connection setup and listening preferences. The HA diagnostic checklist has no preference editor. **Settings → Music Assistant** owns the local receiver switch; remote library/player configuration remains in Music Assistant on Home Assistant.

**Settings → Music Assistant → YouTube Music (Free)** checks the server associated
with the selected Music Assistant player. On Home Assistant OS it uses the
current Home Assistant login and the app's authenticated Ingress API. The
player's registry entry and its configuration URL must match the selected
integration and the app. The checks use the provider domain `ytmusic_free`.
The page distinguishes an available source, a missing package, a package
awaiting configuration, a disabled instance and an unavailable instance.
Standalone Music Assistant, an account without inventory access or an
unverified server link displays an unavailable inventory instead of an
installation warning. Existing playback uses the regular integration.

Install the community package on the Music Assistant server using its
[deployment procedure](https://github.com/sproft/ytmusic-free-provider#installation-home-assistant-os),
then add it under **Music Assistant → Settings → Music sources** and recheck
from Alfred. The Music Assistant API sets up sources already present on the
server. Installing provider files and making them survive app recreation
is a server administration task. The inventory check reads the selected app.
Provider podcast episodes reported by Home Assistant with a generic music
type still use Alfred's native podcast timeline and seek controls when the
episode URI identifies the media type and the selected player supports seeking.

The Music Assistant diagnostics page also shows the observed source status.
Open Settings for configuration and installation guidance. A provider check
in progress is neutral.

<a id="automatic-youtube-music-package-recovery"></a>

### SSH key, YouTube Music installation and automatic reinstallation

In **Settings → Connections → Music Assistant → SSH key**, Alfred explains the
purpose of the key and guides the administrator through the setup:

1. Select **Check requirements**. Use the QR code if Home Assistant OS needs the
   [Advanced SSH & Web Terminal app](https://github.com/hassio-addons/app-ssh),
   an SSH port exposed on the local network, or Docker access. This discovery
   uses the linked account, selected Music Assistant player and Supervisor app.
   It requires an administrator account and a local hostname or IPv4 address.
2. Choose **Authorize SSH key** to generate a dedicated key on the Lenovo.
   Alfred adds the public half to the SSH app and starts or restarts that app.
   Alfred reads the public server identity from the authenticated app log
   using a unique marker and pins it before connecting. The private half stays
   on the Lenovo. SSH grants administrative access through the app’s Docker
   permission. Alfred keeps the SSH network and protection settings the
   administrator chose.
3. **Verify SSH access** checks authentication, Docker access and the selected
   Music Assistant container without copying files or restarting Music Assistant.
   It distinguishes a rejected key, a host identity problem, a network
   problem and an unavailable container. Guided setup distinguishes app
   discovery, permission, configuration, startup and local tool failures.
4. When Alfred verifies the package is missing, **Install YouTube Music Free**
   copies the bundled provider into the selected Music Assistant app and
   restarts that app. Once Music Assistant is back, open **Music Assistant →
   Settings → Music sources** and add **YouTube Music Free** as a source. The
   package is a Music Assistant provider installed inside the app on Home
   Assistant OS.
5. **Automatic reinstallation** starts off and can be enabled independently
   of the SSH key. It checks periodically after reconnect and reinstalls only
   when the authenticated inventory confirms that the provider disappeared.
   It retries at most once every five minutes. Turning the switch off keeps
   the key available for a manual check or install.

Alfred accepts current Supervisor `app_<slug>` container names and legacy
`addon_<slug>` names for the same discovered slug. The SSH helper verifies the
image and the runtime path and refuses ambiguous targets. It pins the running
container ID for the operation. The
[helper](../tools/music-assistant/restore-youtube-music-free.sh) and upstream
v1.2.3 archive ship in `/opt/home-companion/maintenance`. The helper checks
the archive and publishes the complete package into the target in one move.
The existing Music Assistant data and configured source survive reinstallation.

SSH key selection and the switch persist for each Home Assistant account and
Music Assistant integration. Existing active profiles migrate as enabled.
To revoke a key, an administrator removes the Lenovo's entry under
**Advanced SSH & Web Terminal → Configuration → ssh.authorized_keys** and
restarts the app. A replacement key can be configured from the same Settings
page. The initial Home Assistant QR grants HA API access. SSH authorization
uses the separate Settings confirmation.

Existing SSH profiles can be selected and verified in the same screen.
Provision them under `music-maintenance` (mode `0700`) in the Lenovo's
`paths.state_dir`. The application user must own the private key, trusted
OpenSSH `known_hosts` file and `NAME.ssh.json` profile (mode `0600`). The
profile supplies `destination`, `port`, `container`, `key` and `known_hosts`.
On-screen private-key entry is unavailable. Standalone Music Assistant uses
its own installation procedure. The guided installation and reinstallation
controls require the selected HAOS app.

## Visible problems before entering diagnostics

The overview (**More**) marks each integration's tile using typed health, not translated text or resource names:

| State | Badge |
| --- | --- |
| Failed connection, unavailable resource or failed verification | Red `!` |
| Incomplete setup, warning, unknown verification or limited verification | Yellow `!` |
| Healthy | None |
| Explicitly disabled or intentionally skipped optional feature | None |

Red takes precedence over yellow. Checks and reconnects retain the last known failure until a new observation confirms recovery; entering a page alone does not clear a badge. Successful checks remove the badge. No resource count or provider name is assumed. A lack of events/items is not a failure when the resource itself is healthy.

Home Assistant aggregates its check levels. Music Assistant aggregates prerequisites, player, receiver and volume confirmation, and refreshes read-only checks through the existing worker at most once per minute when idle. A receiver explicitly switched off is neutral. Frigate checks a configured, enabled stream in a background worker once per minute, reusing the existing RTSP verification. Missing setup is yellow; an unreachable or missing stream is red. Authentication-required or encrypted streams remain yellow when the lightweight check cannot confirm them; Preview checks the actual decoder. Decoder failures also reach the overview and clear after video recovery. Disabled video is neutral and starts no new stream probe. No decoder is started solely to draw a badge.

## Verification

Test healthy, warning, failed, disabled, missing and recovered states; warning/failure precedence; a healthy empty calendar; permanent Settings entry points; and conditional recovery navigation. Use unrelated synthetic accounts/resources and the existing native screenshot/touch harness. This change adds no runtime package or Rust dependency and uses existing bounded workers and Slint components.

## Standby and navigation regressions

A Music Assistant player that is reachable but off and has no volume attribute is **Ready · player in standby**. Its volume row explains that synchronization occurs on the next start. This is distinct from a disconnected receiver, unavailable player, missing volume while powered on, or failed confirmation; those states have warning/failure levels and appropriate retry actions. Do not describe every unavailable volume observation as an indefinite wait, and do not power on a player simply to make a check green. Playback verification must distinguish the server's playing state, volume confirmation and actual PCM receipt.

Every row in an absolutely positioned settings group needs an explicit position. In particular, the two Home Assistant settings rows occupy disjoint vertical ranges; the first must not default to centering inside their shared group. Verify several touch points inside each row and the return path using the real UI page callbacks, alongside a native screenshot. A test that only checks a destination page string or replaces its controller callback is insufficient to validate the complete flow. Listening preferences return to the settings page that opened them.

## Frigate overview and checklist — 17 November 2026

The More tile uses a compact localized connection summary: Connected, Check needed,
Disconnected, Set up required, or Disabled. Its shared tile geometry and typography match
Home Assistant and Music Assistant. Detailed RTSP explanations remain inside the page.
The summary derives from typed configuration and health fields, never translated messages
or stream names. A configured address alone does not prove connectivity.

More → Frigate uses the shared checklist rows for the video address, RTSP reachability
and video decoding. The banner, scroll area, row spacing, colour legend and bottom
Check again/Preview actions follow Music Assistant. An untested decoder is explicitly
unchecked; disabled video is neutral. Failure takes precedence over warning, and
recovery updates the overview without opening diagnostics.

Settings → Frigate remains the permanent setup entry. A diagnostic repair shortcut is
shown only while attention is needed and returns to the same checklist. Fresh installs
can enter an address, scan the existing QR flow or discover and explicitly select an HA
candidate. Missing resources, multiple candidates, discovery/permission failures, RTSP
authentication, missing streams and disconnected servers retain existing setup/retry behavior.
No preference schema, discovery API, account binding or saved stream changes. Manual RTSP
works without HA. Authenticated/encrypted streams still require Preview for decoder
verification; native hardware-decoder platform limitations remain unchanged.

Verification uses the `podcast_preview` example's `frigate-check-` modes `more`, `healthy`,
`fresh`, `failed`, `auth`, `decoder-failed`, `disabled`, `english` and `suspended`. Two unrelated synthetic
stream hosts/ports/paths exercise real 800×1280 native screens, summaries, severity precedence,
recovery outside diagnostics, disabled neutrality, Check/Preview, conditional repair and
permanent Settings navigation. Fixtures use no real server, household identifier or audio.

The Frigate presentation update passed 300 Rust unit/integration tests (one existing
surfaceless EGL ignore) and nine synthetic native status/navigation cases. The final
ARM64 build includes the concurrently verified voice-guide title-alignment correction.
On-device native screenshots confirmed the compact Connected tile and all three checklist
rows. Real touch events exercised entry, Check again and return navigation. After normal
post-restart diagnostic retries, all three overview badges were clear, both services were
active with zero automatic restarts, and all seven installed hashes matched the release.
Preferences and volume were preserved. These UI checks did not start audio playback or
change the Frigate server. Evidence is kept in the installer's private `frigate-style/`
directory; portable synthetic previews are in workspace `docs/anteprime/frigate-style/`.

A pending decoder that navigation intentionally suspends is unchecked/neutral, rather than
an indefinitely Connecting warning. RTSP warnings and real decoder failures remain visible
until a new observation confirms recovery. The `suspended` fixture verifies both cases.
The installed release is `98438c90e05fcc3229e38493fac609cc79648765c6ceed53d6915dfc2ec73f2d`.


## Initial connection is progress, not a repair request

On an already linked installation, a first connection/check in progress must be neutral: Home says “Connecting”, with no “fix something” action or warning/failure badge caused only by not-yet-loaded state. Only an actual failed check or a bounded connection timeout becomes an error. The initial state is explicit, does not recur on every normal poll, and ends automatically when the initial checks complete. Fresh missing configuration still has its setup path; established failures remain visible during retries. Apply this distinction to future connection/setup work as well.


## Home Assistant when the network is still starting

A linked device checks the configured Home Assistant endpoint as soon as it starts.
Route, DNS and transport failures before the WebSocket is authenticated, including
a temporarily unreachable token refresh, retry about once a second during the
30-second startup window. The Home card shows “Connecting” and the overview
has no warning badge for this progress. A calendar connection error while startup
is still pending does not end the window. After the Home Assistant link works,
Alfred requests a fresh calendar check if its observation is missing or failed.
A rejected credential, unsupported
endpoint or refused permission still surfaces as a check failure. During a
longer transport outage, the timeout is visible and the existing worker retries
about every 15 seconds. Successful checks clear the startup warning without
opening Settings or diagnostics. The window uses monotonic time and works on
either wired or wireless links. Each startup attempt is logged with stage,
elapsed time and OS error number where available.

The existing QR and token-file setup paths are used in the same way as before.
The retry policy uses the configured endpoint and makes no changes to saved
credentials, selected calendars or account scope. The diagnostic connector
uses the existing plain HTTP/WebSocket endpoint and has no new TLS transport.
Checks after a successful connection retain their own warning, failure and
skipped states, including disabled and empty calendars. For example, a wrong
token remains visible even if a calendar previously succeeded.

The setup worker tests exercise an initially unreachable synthetic server and
a second synthetic server that rejects credentials, each with a separate token
file and arbitrary resource identifier. The controller checks neutral startup,
late calendar recovery after a timeout and the existing immediate error state.

## Home Assistant recovery during use

When a configured satellite reconnects through Wyoming, the existing setup
worker immediately repeats its read-only Home Assistant checks. If the
connection still fails, the server responds with a temporary HTTP error, or
an enabled integration is still loading, the worker checks again after
15 seconds. The calendar worker also receives a refresh request. Home and the
overview keep the observed error until a check confirms recovery. They then
clear the stale warning automatically, even when the user stays on Home.
Successful recovery does not require a repair command or a change of settings.

The worker uses the configured endpoint and existing credentials. There is no
new setting, resource choice, worker thread or transport. Missing credentials,
rejected permissions and persistent configuration errors retain their existing
diagnostics. Disabled entries do not trigger repeated checks. Unlinking cancels
pending recovery. The journal records completed recovery checks under
`event=ha_recovery` and reports whether another check is scheduled.

The synthetic setup-worker test covers a separate late server and rejected
credentials, followed by a temporary HTTP 503 and a still-loading Wyoming
integration on the first account. It observes the final healthy state without
opening diagnostics or requesting a manual retry. The headless controller also
checks that a socket reconnect alone does not erase a confirmed failure, and
that successful checks clear the Home repair card and badge.
