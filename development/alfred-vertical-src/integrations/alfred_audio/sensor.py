# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Expose routing diagnostics without audio, transcripts, keys or prompts."""
from homeassistant.components.sensor import SensorEntity
from homeassistant.helpers.dispatcher import async_dispatcher_connect
from . import DOMAIN

async def async_setup_entry(hass, entry, add_entities):
    add_entities([AudioRoute(hass, entry)])

class AudioRoute(SensorEntity):
    _attr_name = "Alfred Audio Route"
    _attr_icon = "mdi:routes"
    _attr_should_poll = False
    def __init__(self, hass, entry):
        self.hass, self.entry = hass, entry
        self._attr_unique_id = entry.entry_id + "_route"
    async def async_added_to_hass(self):
        self.async_on_remove(async_dispatcher_connect(self.hass, DOMAIN + self.entry.entry_id, self.async_write_ha_state))
    @property
    def native_value(self): return self.hass.data[DOMAIN][self.entry.entry_id]["route"]
    @property
    def extra_state_attributes(self):
        runtime = self.hass.data[DOMAIN][self.entry.entry_id]
        return {"status": runtime["status"], "recent_attempts": runtime["attempts"]}
