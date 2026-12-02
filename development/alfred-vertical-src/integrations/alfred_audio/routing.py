# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Bounded audio handoff and ordered retries, independent of Home Assistant."""
from __future__ import annotations
import asyncio
from collections import OrderedDict
from dataclasses import dataclass
import io
import re
import secrets
import time
import wave

PREFIX = "[alfred-audio:"
TOKEN_PATTERN = re.compile(r"\[alfred-audio:[0-9a-f]{32}\]\Z")
MAX_AUDIO_BYTES = 16000 * 2 * 60
MAX_TURNS = 6
PENDING_TTL = 90
HISTORY_TTL = 900
INPUT_LANGUAGES = ("it", "it-IT", "it-CH", "en", "en-US", "en-GB", "en-CA", "en-AU",
                   "en-NZ", "en-IE", "en-IN", "en-ZA")
AUDIO_PROMPT = (
    "Listen to the attached audio and follow the agent's instructions and tool permissions. "
    "First call audio_input_text with the exact words spoken, in their original language. "
    "Then answer the request in the user's language. The transcript is internal metadata."
)

ERROR_MESSAGES = {
    "agent": ("L’assistente Google non è disponibile.", "The Google assistant is unavailable."),
    "expired": ("La richiesta vocale è scaduta. Puoi ripeterla?", "The voice request expired. Please say it again."),
    "interrupted": ("La richiesta è stata avviata, ma la risposta si è interrotta. Non ripeto il comando automaticamente.",
                    "The request started, but the reply was interrupted. The command will not be repeated automatically."),
    "timeout": ("La richiesta è stata avviata, ma non ho ricevuto tutta la risposta. Non ripeto il comando automaticamente.",
                "The request started, but the full reply did not arrive. The command will not be repeated automatically."),
    "unavailable": ("Non riesco a elaborare la richiesta vocale in questo momento. Puoi riprovare?",
                    "I cannot process the voice request right now. Could you try again?"),
}


def error_message(key, language):
    italian = (language or "").lower().replace("_", "-").split("-")[0] == "it"
    return ERROR_MESSAGES[key][0 if italian else 1]


@dataclass
class AudioTurn:
    pcm: bytes
    metadata: object
    created: float
    conversation: str | None = None
    transcript: str | None = None

    def wav(self) -> bytes:
        out = io.BytesIO()
        with wave.open(out, "wb") as audio:
            audio.setnchannels(1)
            audio.setsampwidth(2)
            audio.setframerate(16000)
            audio.writeframes(self.pcm)
        return out.getvalue()

class TurnStore:
    """Single-use input tokens; bounded history remains in RAM for follow-ups."""
    def __init__(self, clock=time.monotonic):
        self.clock = clock
        self.turns: OrderedDict[str, AudioTurn] = OrderedDict()

    def purge(self):
        now = self.clock()
        for token, turn in list(self.turns.items()):
            ttl = HISTORY_TTL if turn.conversation else PENDING_TTL
            if now - turn.created >= ttl:
                del self.turns[token]

    def put(self, pcm, metadata):
        self.purge()
        if not pcm or len(pcm) > MAX_AUDIO_BYTES or len(pcm) % 2:
            raise ValueError("Invalid or oversized PCM input")
        if len(self.turns) >= MAX_TURNS:
            previous = next((k for k, v in self.turns.items() if v.conversation), None)
            if previous is None:
                raise ValueError("Audio handoff is busy")
            del self.turns[previous]
        token = PREFIX + secrets.token_hex(16) + "]"
        self.turns[token] = AudioTurn(bytes(pcm), metadata, self.clock())
        return token

    def claim(self, token, conversation):
        self.purge()
        turn = self.turns.get(token)
        if turn is None or turn.conversation is not None:
            raise ValueError("Expired or already consumed audio turn")
        turn.conversation = conversation
        return turn

    def history(self, token, conversation):
        self.purge()
        turn = self.turns.get(token)
        return turn if turn and turn.conversation == conversation else None

class RoutesExhausted(Exception):
    """Every route failed before any tool could run."""

class RetryBlocked(Exception):
    """An earlier attempt may already have executed a tool; never replay it."""

async def run_routes(routes, can_retry, observe, timeout=105):
    """Try direct audio, then STT routes; propagate cancellation immediately."""
    async with asyncio.timeout(timeout):
        for name, operation in routes:
            observe(name, "trying")
            try:
                result = await operation()
            except Exception as error:
                observe(name, type(error).__name__)
                if not can_retry():
                    raise RetryBlocked from error
            else:
                observe(name, "success")
                return result
    raise RoutesExhausted

async def replay(pcm):
    """Replay identical PCM for every fallback, without sharing an iterator."""
    for offset in range(0, len(pcm), 3200):
        yield pcm[offset:offset + 3200]

class Proxy:
    def __init__(self, original):
        self.original = original

    def __getattr__(self, name):
        return getattr(self.original, name)

class AudioClientProxy(Proxy):
    """Decorate one per-turn client; keep HA's prompt and tool implementation."""
    def __init__(self, original, store, conversation, make_part, make_text=lambda text: text, initial_config=None):
        super().__init__(original)
        self.aio = Proxy(original.aio)
        self.aio.chats = AudioChatsProxy(original.aio.chats, store, conversation, make_part, make_text, initial_config)

class AudioChatsProxy(Proxy):
    def __init__(self, original, store, conversation, make_part, make_text=lambda text: text, initial_config=None):
        super().__init__(original)
        self.store, self.conversation, self.make_part = store, conversation, make_part
        self.make_text = make_text
        self.initial_config = initial_config

    def parts(self, parts):
        out = []
        for part in parts:
            text = part if isinstance(part, str) else getattr(part, "text", None)
            if isinstance(text, str) and TOKEN_PATTERN.fullmatch(text):
                turn = self.store.history(text, self.conversation)
                text_part = AUDIO_PROMPT if turn else "Earlier voice request: use the reply already provided."
                out.append(text_part if isinstance(part, str) else self.make_text(text_part))
                if turn:
                    out.append(self.make_part(turn.wav()))
            else:
                out.append(part)
        return out

    def create(self, *args, **kwargs):
        # HA reconstructs history on follow-ups; keep bounded original audio attached.
        from copy import copy
        history = []
        for original in kwargs.get("history", []):
            message = copy(original)
            if getattr(message, "role", None) == "user":
                message.parts = self.parts(message.parts or [])
            history.append(message)
        if "history" in kwargs:
            kwargs["history"] = history
        chat = self.original.create(*args, **kwargs)
        return AudioChatProxy(chat, self.parts, self.initial_config(kwargs.get("config")) if self.initial_config else None, kwargs.get("config"))

class AudioChatProxy(Proxy):
    def __init__(self, original, parts, initial_config=None, default_config=None):
        super().__init__(original)
        self.parts = parts
        self.initial_config = initial_config
        self.default_config = default_config

    async def send_message_stream(self, message, **kwargs):
        if self.initial_config is not None:
            kwargs["config"] = self.initial_config
            self.initial_config = None
        elif self.default_config is not None:
            kwargs["config"] = self.default_config
        return await self.original.send_message_stream(message=self.parts(message), **kwargs)

def choose_language(requested, supported):
    """Preserve the requested language across regional STT identifiers."""
    if requested in supported:
        return requested
    base = requested.replace("_", "-").split("-")[0].lower()
    return next((value for value in supported if value.replace("_", "-").split("-")[0].lower() == base), None)

def normalize_transcript(text):
    """Only bounded, nonempty model-recognized text can update user context."""
    if not isinstance(text, str):
        return None
    text = text.strip()
    return text if text and len(text) <= 2000 else None

def external_tools_started(content, internal_name):
    return any(call.tool_name != internal_name for item in content for call in (getattr(item, "tool_calls", None) or []))
