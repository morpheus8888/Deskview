# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Configure only existing HA entities; no additional API key is collected."""
import probatio
from homeassistant.config_entries import ConfigFlow
from homeassistant.components import conversation, stt
from homeassistant.helpers.selector import EntitySelector, EntitySelectorConfig
from . import DOMAIN

class AudioConfigFlow(ConfigFlow, domain=DOMAIN):
    VERSION = 1
    async def async_step_user(self, user_input=None):
        errors = {}
        if user_input is not None:
            source = conversation.async_get_agent(self.hass, user_input["source_agent"])
            engines = [stt.async_get_speech_to_text_engine(self.hass, user_input[key]) for key in ("google_stt", "whisper_stt")]
            if source is None or not hasattr(source, "_genai_client") or any(engine is None for engine in engines):
                errors["base"] = "invalid_entities"
            elif user_input["google_stt"] == user_input["whisper_stt"]:
                errors["base"] = "invalid_entities"
            else:
                await self.async_set_unique_id("alfred_direct_audio")
                self._abort_if_unique_id_configured()
                return self.async_create_entry(title="Alfred Direct Audio", data=user_input)
        return self.async_show_form(step_id="user", data_schema=probatio.Schema({
            probatio.Required("source_agent", default="conversation.alfred"): EntitySelector(EntitySelectorConfig(domain="conversation")),
            probatio.Required("google_stt", default="stt.google_ai_stt"): EntitySelector(EntitySelectorConfig(domain="stt")),
            probatio.Required("whisper_stt", default="stt.faster_whisper"): EntitySelector(EntitySelectorConfig(domain="stt")),
        }), errors=errors)
