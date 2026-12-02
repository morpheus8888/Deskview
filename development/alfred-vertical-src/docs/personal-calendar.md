<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Calendar discovery and account-scoped choices

Every modification must support other people's installations. The binding requirement is in the workspace and application `AGENTS.md` files. Calendar discovery is a reference implementation: standard APIs, explicit setup, account isolation and tests with unrelated identifiers. It does not infer ownership from a person's name, dashboard layout, room, integration provider or entity name.

## Setup for any connected installation

1. Link Home Assistant using the existing QR login.
2. Open **Settings → Calendars**. While setup or a calendar problem needs attention, **Reminders → Choose calendars** and the calendar diagnostic row can offer shortcuts to the same settings page.
3. Select any of the calendars available to that account, including shared calendars, and save. Saving an empty selection explicitly disables calendar synchronization for that account.

A fresh account with calendars sees a choice-required state and a setup action on Home. An account with no calendars sees an explanation and Refresh; it can add calendars using Home Assistant's normal integrations and return here. Local voice reminders remain usable independently. The chooser supports up to 512 available calendars and up to 32 selected calendars. No additional Home Assistant dashboard, helper, add-on or API key is required.

Preferences live in the brain's SQLite database, keyed by the configured Home Assistant server URL and authenticated user ID. Names are display text. Different accounts on one server, and the same user ID on different servers, never inherit choices. Reconnecting and restarting retain saved choices. Changing accounts withdraws the previous account's imported notifications; explicit unlink does the same. Reusing a selection through another server alias is intentionally not automatic. Old `[calendar].dashboard` settings are accepted for upgrades but ignored; there is no dashboard lookup or implicit household-specific migration. Existing installations make an explicit choice through the same chooser or the private control endpoint.

## Discovery, permissions and time zones

The worker reads `auth/current_user`, `get_states` and `get_config` with one pinned authenticated connection. [`get_states`](https://contributors.home-assistant.io/core/internals/permissions/) is Home Assistant's permission-filtered API; only calendar entities available to the current account enter the catalog. An administrator may see calendars belonging to other people: availability is not ownership, and nothing is selected automatically. Labels such as Personal or Shared are not guessed from names.

Selected calendars are read using the standard read-authorized `/api/calendars/{entity_id}` API. This works with calendar providers exposed through Home Assistant's calendar contract, including read-only calendars; editing permissions are not required. The small reader uses the existing Python runtime and standard library, with no new Rust dependency. Request size, response size, total events, workers and elapsed time are bounded. Credentials travel on stdin, never in process arguments or logs. Cross-origin redirects are refused and HTTPS certificates are verified by the reader.

Dates and naive event times are interpreted in Home Assistant's configured IANA time zone using Python's standard `zoneinfo`. Timed events with offsets keep their absolute time. All-day events notify once at 09:00 on their first day in Home Assistant's time zone, including daylight-saving changes; they do not assume the device or maintainer is in that zone. The runtime image must provide Python and the system time-zone database, which are existing platform dependencies. `tzdata` is already present in the Debian device image and is now an explicit application-installer requirement as well (about 1.4 MiB on the reference host, version-dependent); no new Rust dependency is required.

This feature uses the app's existing Home Assistant connection. The current shared body/brain WebSocket transport supports local HTTP connections; a deployment requiring an HTTPS-only WebSocket connection is an existing platform limitation, not solved or silently downgraded here. A provider must expose events through Home Assistant's standard calendar API. Unsupported or failed capabilities are reported in the connection diagnostics rather than claimed to work universally.

## Synchronization and recovery

The independent worker reads appointments overlapping the current time and the next seven days every minute. The Reminders page contains a calendar agenda as well as local reminders: an event already in progress remains visible until its exclusive end, including multi-day all-day events. The reader preserves actual start/end boundaries separately from the all-day notification time. Date-only labels retain Home Assistant calendar dates even when the device uses another timezone. Saving a selection and credential changes wake it immediately. A scheduled reminder uses the existing card, acknowledgement, snooze and quiet-hour behavior. Newly discovered appointments whose notification time is already past never create a late alert. This does not hide an ongoing event from the agenda. Finished events disappear after their end. Future calendar notifications retain their cancellation action; cancelling an alert leaves the calendar entry visible with a cancellation label and does not change Home Assistant. Home Assistant expands recurring occurrences; SQLite identities prevent duplicates through polling and restarts. UIDs and recurrence IDs are retained when provided. Otherwise identity uses occurrence start and title; identical simultaneous events without identifiers cannot be distinguished.

A complete successful snapshot reconciles edits and removals. Read failures preserve the last complete agenda and reminders already synchronized for the same verified account. The durable agenda is isolated and cleared alongside calendar choices on account/server change or unlink. It is withheld after restart until account identity is verified. Removing a calendar from the selection withdraws that calendar's pending/delivered reminders and snoozes while preserving retained calendars' identities and local voice reminders. Cancelling an imported reminder on the device suppresses its notification; it does not delete the calendar event in Home Assistant.

Calendar diagnostics show choice required, no calendars, explicitly disabled, healthy, unavailable or error states. Only incomplete setup or a failed check has an action into the chooser; healthy and explicitly disabled rows have no settings button. No calendars is a yellow setup warning. The permanent entry is Settings → Calendars, as required by [Settings and diagnostics](settings-and-diagnostics.md). Missing selected calendars remain visible as unavailable rows so they can be removed. A stale chooser cannot save over a changed account or a newer preference revision. The Home attention card includes real errors and the initial choice-required state, and clears after recovery or an explicit disabled choice. The token-renewal grace handles short handovers; persistent authentication failures still appear.

## Verification and packaging

```sh
python3 thinksmart-installer/development/build-podcasts.py calendar-test
python3 thinksmart-installer/development/build-podcasts.py calendar-arm64
python3 -m unittest discover -s thinksmart-installer/development/alfred-vertical-src/crates/brain/tests -p 'test_calendar_fetch.py'
```

Regressions cover fresh setup without any dashboard, arbitrary calendar names and IDs, multiple selected calendars, shared calendars, unavailable/missing calendars, explicit disable, stale revisions, different accounts and servers, restart persistence, selective withdrawal, local-reminder preservation, token handover and timezone normalization. The native chooser is also rendered and exercised with synthetic data. Ship the matching body, brain and locales together. The existing installer copies the chooser as compiled UI; fresh `brain.toml` files require no calendar-specific settings. Deployment records and physical-device verification belong in private state and the workspace status document, not in portable source.

## Ongoing-event and standby audit

Regression coverage includes an appointment that started earlier and ends days later: it remains visible without creating a late notification, survives repeated polling/restart, expires at the exclusive end, and cannot leak to another account. Future notifications and snoozes remain actionable without duplicate rows. The Python reader checks interval validity and DST boundaries; native previews exercise the resulting agenda. See `settings-and-diagnostics.md` for the separate settings and health rules.

## Home summary

The Home now shows active all-day events separately from timed events in progress or due within 24 hours. Local reminders and snoozes share the timed slot without duplicating calendar notifications. The summary opens the complete Reminders agenda and keeps a fixed music-player area. Its geometry, priority rules and verification are documented in [Home agenda and fixed music player](home-calendar.md). Calendar choices remain in Settings.
