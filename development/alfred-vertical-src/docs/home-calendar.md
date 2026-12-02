<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Home agenda and fixed music player

The Home uses the approved native 800×1280 layout. The clock retains its 160 px type at y=16, 48 px above its former position. A compact row at y=208 combines the localized weekday (20 px), date (24 px) and real weather when available. The music player stays at (64,400), 672×88; Home actions start at y=524 and the optional camera keeps its 800×600 allocation from y=680.

## Event selection

The UI uses the brain's existing verified `jobs.list` agenda and pending notifications. No extra account, calendar provider, API, polling worker or dependency is added.

- All-day events appear only while their actual start/end interval is active. Future all-day events remain in the full agenda until they start. The exclusive end removes finished events. No artificial notification time such as 09:00 appears in this line.
- Timed calendar events in progress precede the next future appointment within 24 hours. Local voice reminders and snoozed notifications use the same timed slot. Imported calendar notifications are deduplicated by their mapped job ID.
- One active all-day event and one timed item can be shown. Additional eligible items are counted as `+N`. The entire agenda panel opens Reminders with one full-size touch target; the two text lines are not separate narrow targets.
- Names and titles never imply ownership, priority or all-day classification. Selection relies on typed timestamps and metadata from the account-scoped agenda. Changing server/account, unlinking or losing verification clears cached Home data until it is read again. Dates are localized; all-day date labels retain the HA calendar dates.

## Space and priority

With a player, the calendar occupies (64,284), 672×80, with two 24 px lines, 8 px padding and a 36 px gap before the player. Long text uses ellipsis and cannot cover pause/next. The player ends 36 px before Home actions. Paused sessions retain the player and its controls.

Without a player, two calendar lines can expand into the same reserved space, up to 204 px high. A single line retains an 80 px panel and may wrap for readability. No eligible items means no agenda panel.

Status/setup failures, delivered reminders and running timers retain priority in camera mode. Their native context card temporarily owns the calendar slot; when no player is present, the calendar can appear below it at y=384. A delivered reminder retains its acknowledgement action. Context cards open their existing destinations and never hide the player. Ringing timers, conversations and due-notice overlays retain their existing full-screen behavior. DND controls automatic audio rather than Home visibility.

Without a camera, the same header/agenda/player/action layout is used and up to three other context cards appear in the free lower region starting at y=704. The player and upcoming agenda no longer consume those context-card slots. Settings remain in Settings; the Home only opens content or diagnostics.

## Verification

Pure regressions cover active all-day intervals, exclusive ends, the 24-hour timed window, arbitrary titles, metadata classification, local/snoozed reminders and duplicate notification IDs. The native preview exercises actual Home components and callbacks with normal, long-text/many-event, paused, no-player, all-day-only, empty, camera-free, urgent and weather cases. The deployed release is verified using actual Home state and a native screenshot on the device. This adds no Rust/runtime dependency and reuses the bounded existing calendar worker.


## Startup and refresh ordering

Calendar discovery and agenda synchronization run independently of UI navigation. The existing bounded worker wakes when the body's token arrives, the account changes, a selection is saved or an explicit refresh is requested; its 60-second periodic wait is interruptible. An initial missing token is `waiting`, including a configured fallback token path whose file has not arrived yet; a real request or rejected credential remains an error. Opening Calendars or Reminders is never required to fill Home.

On subscription/reconnection, the body requests status, catalog and agenda immediately. Catalog invalidation and agenda replies are applied in their actual message order: a scope change removes earlier data, while a fresh reply later in the same UI drain is retained. Updates do not depend on pending-notification counts or on a new clock minute. The periodic refresh remains a fallback; no new worker, provider or runtime dependency is added.

For a previously linked installation, the first Home connection state is a neutral **Connecting** card with no repair action or warning badge. The first HA check starts immediately instead of waiting a minute. Progress ends after HA checks, the calendar's first terminal result and the core connection complete. A real failed check ends progress immediately; an unfinished initial attempt times out after 30 seconds and becomes an error. Recovery clears the error. An unlinked fresh installation retains its ordinary setup flow. Later established failures and explicitly disabled optional features keep their existing diagnostic semantics.

Regressions cover two unrelated scopes, both catalog/reply orders, unchanged notification counts, empty agendas, disconnect/reconnect and account invalidation. A real brain-process test checks credential handover, selection and explicit refresh without waiting a minute. Native controller tests keep the page on Home and capture first-connection progress, agenda content and a timed-out attempt. Live cold-start checks record the Home model before any calendar/reminder navigation.
