# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""The same audio model supplies input text for context and native memory."""
import probatio
from homeassistant.components import conversation
from homeassistant.helpers import llm
from .routing import normalize_transcript

TRANSCRIPT_TOOL = "audio_input_text"

class InputTranscript(llm.Tool):
    name = TRANSCRIPT_TOOL
    integration = "alfred_audio"
    description = "Record the exact words spoken in the attached user audio, before answering or using other tools. Do not answer the request in this field."
    parameters = probatio.Schema({probatio.Required("text"): probatio.All(str, probatio.Length(min=1, max=2000))})
    annotations = llm.ToolAnnotations(read_only=True, destructive=False, idempotent=True, open_world=False)

    def __init__(self, turn, token, chat_log, index):
        self.turn, self.token, self.chat_log, self.index = turn, token, chat_log, index

    async def async_call(self, hass, tool_input, llm_context):
        text = normalize_transcript(tool_input.tool_args.get("text"))
        if not text:
            return llm.ToolResult(data={"stored": False}, error=True)
        self.turn.transcript = text
        self.chat_log.content[self.index] = conversation.UserContent(content=text)
        publish(hass, self.token, text)
        return llm.ToolResult(data={"stored": True})

def publish(hass, token, text):
    hass.bus.async_fire("alfred_audio_transcript", {"handoff": token, "text": text})
