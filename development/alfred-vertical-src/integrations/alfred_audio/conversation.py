# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Reuse the configured Alfred Gemini agent and its guarded Home Assistant tools."""
import asyncio
from copy import copy
from dataclasses import replace
import logging
from google.genai.types import Part, ToolConfig, FunctionCallingConfig
from homeassistant.components.google_generative_ai_conversation.entity import MAX_TOOL_ITERATIONS
from homeassistant.components import conversation, stt
from homeassistant.components.stt import SpeechResultState
from homeassistant.helpers.intent import IntentResponse, IntentResponseErrorCode
from . import DOMAIN
from .transcript import InputTranscript, TRANSCRIPT_TOOL, publish
from .routing import AudioClientProxy, TOKEN_PATTERN, replay, run_routes, RoutesExhausted, RetryBlocked, choose_language, external_tools_started

_LOGGER = logging.getLogger(__name__)

async def async_setup_entry(hass, entry, add_entities):
    add_entities([AudioAgent(hass, entry)])

class AudioAgent(conversation.ConversationEntity):
    _attr_name = "Alfred Direct Audio"
    _attr_supported_features = conversation.ConversationEntityFeature.CONTROL
    # Buffer a complete answer so failed pre-tool attempts cannot speak twice.
    _attr_supports_streaming = False
    def __init__(self, hass, entry):
        self.hass, self.entry = hass, entry
        self._attr_unique_id = entry.entry_id + "_agent"

    @property
    def supported_languages(self): return "*"

    async def _async_handle_message(self, user_input, chat_log):
        runtime = self.hass.data[DOMAIN][self.entry.entry_id]
        store = runtime["store"]
        source_id = self.entry.data["source_agent"]
        source = conversation.async_get_agent(self.hass, source_id)
        if source is None or not hasattr(source, "_genai_client"):
            return self.error(user_input, chat_log, "L'assistente Google non è disponibile.")
        source_input = replace(user_input, agent_id=source_id)
        if not TOKEN_PATTERN.fullmatch(user_input.text):
            return await source._async_handle_message(source_input, chat_log)
        try:
            turn = store.claim(user_input.text, chat_log.conversation_id)
        except ValueError:
            return self.error(user_input, chat_log, "La richiesta vocale è scaduta. Puoi ripeterla?")
        base = len(chat_log.content)

        def can_retry():
            return not external_tools_started(chat_log.content[base:], TRANSCRIPT_TOOL)

        def reset(text):
            del chat_log.content[base:]
            chat_log.content[base - 1] = conversation.UserContent(content=text)
            chat_log.llm_input_provided_index = min(chat_log.llm_input_provided_index, len(chat_log.content))

        async def ask(agent, text):
            result = await agent._async_handle_message(replace(source_input, text=text), chat_log)
            data = result.response.as_dict()
            speech = data.get("speech", {})
            if data.get("response_type") == "error" or not any(value.get("speech") for value in speech.values()):
                raise RoutesExhausted
            return result

        async def direct():
            reset(user_input.text)
            options = source.subentry.data
            await chat_log.async_provide_llm_data(
                source_input.as_llm_context("google_generative_ai_conversation"),
                options.get("llm_hass_api"), options.get("prompt"), source_input.extra_system_prompt)
            if chat_log.llm_api is None:
                raise RoutesExhausted
            api = copy(chat_log.llm_api)
            api.tools = [tool for tool in api.tools if tool.name != TRANSCRIPT_TOOL] + [InputTranscript(turn, user_input.text, chat_log, base - 1)]
            chat_log.llm_api = api
            def initial_config(config):
                config = copy(config)
                config.tool_config = ToolConfig(function_calling_config=FunctionCallingConfig(mode="ANY", allowed_function_names=[TRANSCRIPT_TOOL]))
                return config
            delegate = copy(source)
            delegate._genai_client = AudioClientProxy(
                source._genai_client, store, chat_log.conversation_id,
                lambda wav: Part.from_bytes(data=wav, mime_type="audio/wav"),
                lambda text: Part.from_text(text=text), initial_config)
            async with asyncio.timeout(45):
                await delegate._async_handle_chat_log(chat_log, max_iterations=MAX_TOOL_ITERATIONS + 1)
                if not turn.transcript:
                    raise RoutesExhausted
                result = conversation.async_get_result_from_chat_log(source_input, chat_log)
                if result.response.as_dict().get("response_type") == "error":
                    raise RoutesExhausted
                return result

        async def transcribed(engine_id):
            reset(user_input.text)
            engine = stt.async_get_speech_to_text_engine(self.hass, engine_id)
            if engine is None:
                raise RoutesExhausted
            metadata = turn.metadata
            language = choose_language(metadata.language, engine.supported_languages)
            if language is None:
                raise RoutesExhausted
            metadata = replace(metadata, language=language)
            async with asyncio.timeout(20 if engine_id == self.entry.data["whisper_stt"] else 12):
                if isinstance(engine, stt.SpeechToTextEntity):
                    result = await engine.internal_async_process_audio_stream(metadata, replay(turn.pcm))
                else:
                    result = await engine.async_process_audio_stream(metadata, replay(turn.pcm))
            if result.result != SpeechResultState.SUCCESS or not result.text or not result.text.strip():
                raise RoutesExhausted
            reset(result.text)
            turn.transcript = result.text
            publish(self.hass, user_input.text, result.text)
            if chat_log.llm_api is not None:
                chat_log.llm_api.tools = [tool for tool in chat_log.llm_api.tools if tool.name != TRANSCRIPT_TOOL]
            async with asyncio.timeout(20):
                return await ask(source, result.text)

        routes = [
            ("google_audio", direct),
            ("google_stt", lambda: transcribed(self.entry.data["google_stt"])),
            ("whisper", lambda: transcribed(self.entry.data["whisper_stt"])),
        ]
        try:
            return await run_routes(routes, can_retry, runtime["observe"])
        except RetryBlocked:
            runtime["observe"](runtime["route"], "retry_blocked_after_tool")
            return self.error(user_input, chat_log, "La richiesta è stata avviata, ma la risposta si è interrotta. Non ripeto il comando automaticamente.")
        except (RoutesExhausted, TimeoutError):
            if not can_retry():
                runtime["observe"](runtime["route"], "timeout_after_tool")
                return self.error(user_input, chat_log, "La richiesta è stata avviata, ma non ho ricevuto tutta la risposta. Non ripeto il comando automaticamente.")
            runtime["observe"](runtime["route"], "unavailable")
            return self.error(user_input, chat_log, "Non riesco a elaborare la richiesta vocale in questo momento. Puoi riprovare?")

        finally:
            if chat_log.llm_api is not None:
                chat_log.llm_api.tools = [tool for tool in chat_log.llm_api.tools if tool.name != TRANSCRIPT_TOOL]
            store.turns.pop(user_input.text, None)

    def error(self, user_input, chat_log, message):
        response = IntentResponse(language=user_input.language)
        response.async_set_error(IntentResponseErrorCode.UNKNOWN, message)
        return conversation.ConversationResult(response, chat_log.conversation_id)
