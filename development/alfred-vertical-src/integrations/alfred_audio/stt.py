# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Hand original microphone PCM to the conversation stage without transcription."""
import logging
from homeassistant.components.stt import (AudioBitRates, AudioChannels, AudioCodecs,
    AudioFormats, AudioSampleRates, SpeechResult, SpeechResultState, SpeechToTextEntity)
from . import DOMAIN
from .routing import INPUT_LANGUAGES, MAX_AUDIO_BYTES

_LOGGER = logging.getLogger(__name__)

async def async_setup_entry(hass, entry, add_entities):
    add_entities([AudioInput(hass, entry)])

class AudioInput(SpeechToTextEntity):
    _attr_name = "Deskview Direct Audio"
    def __init__(self, hass, entry):
        self.hass, self.entry = hass, entry
        self._attr_unique_id = entry.entry_id + "_input"

    @property
    def supported_languages(self):
        # The input entity transports PCM. Recognition is delegated to the chosen engines.
        languages = list(INPUT_LANGUAGES)
        configured = self.hass.config.language
        if configured and configured.split("-")[0] in ("it", "en") and configured not in languages:
            languages.append(configured)
        return languages
    @property
    def supported_formats(self): return [AudioFormats.WAV]
    @property
    def supported_codecs(self): return [AudioCodecs.PCM]
    @property
    def supported_bit_rates(self): return [AudioBitRates.BITRATE_16]
    @property
    def supported_sample_rates(self): return [AudioSampleRates.SAMPLERATE_16000]
    @property
    def supported_channels(self): return [AudioChannels.CHANNEL_MONO]

    async def async_process_audio_stream(self, metadata, stream):
        data = bytearray()
        try:
            async for chunk in stream:
                if len(data) + len(chunk) > MAX_AUDIO_BYTES:
                    raise ValueError("Audio exceeds sixty seconds")
                data.extend(chunk)
            token = self.hass.data[DOMAIN][self.entry.entry_id]["store"].put(data, metadata)
        except (OSError, ValueError) as error:
            _LOGGER.warning("Audio input unavailable: %s", type(error).__name__)
            return SpeechResult(None, SpeechResultState.ERROR)
        return SpeechResult(token, SpeechResultState.SUCCESS)
