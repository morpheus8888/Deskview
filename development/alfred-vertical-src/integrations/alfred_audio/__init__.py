# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Direct Gemini audio with the existing Google STT and local Whisper as fallbacks."""
from datetime import timedelta
from homeassistant.const import Platform
from homeassistant.core import callback
from homeassistant.helpers import config_validation as cv
from homeassistant.helpers.event import async_track_time_interval
from homeassistant.helpers.dispatcher import async_dispatcher_send
from .routing import TurnStore

DOMAIN = "alfred_audio"
CONFIG_SCHEMA = cv.config_entry_only_config_schema(DOMAIN)
PLATFORMS = [Platform.STT, Platform.CONVERSATION, Platform.SENSOR]

async def async_setup_entry(hass, entry):
    runtime = {"store": TurnStore(), "route": "ready", "status": "ready", "attempts": []}
    def observe(route, status):
        runtime["route"], runtime["status"] = route, status
        runtime["attempts"].append({"route": route, "status": status})
        runtime["attempts"] = runtime["attempts"][-12:]
        async_dispatcher_send(hass, DOMAIN + entry.entry_id)
    runtime["observe"] = observe
    hass.data.setdefault(DOMAIN, {})[entry.entry_id] = runtime
    @callback
    def purge(now):
        runtime["store"].purge()
    entry.async_on_unload(async_track_time_interval(hass, purge, timedelta(seconds=60)))
    await hass.config_entries.async_forward_entry_setups(entry, PLATFORMS)
    return True

async def async_unload_entry(hass, entry):
    if await hass.config_entries.async_unload_platforms(entry, PLATFORMS):
        hass.data[DOMAIN].pop(entry.entry_id)
        return True
    return False
