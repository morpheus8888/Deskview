# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Exercise actual retry, isolation, bounds and SDK handoff behavior."""
import asyncio
from dataclasses import dataclass
import importlib.util
import io
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
import wave

spec = importlib.util.spec_from_file_location("audio_routing", Path(__file__).parents[1] / "alfred_audio/routing.py")
r = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = r
spec.loader.exec_module(r)

class StoreTests(unittest.TestCase):
    def setUp(self):
        self.now = 100.0
        self.store = r.TurnStore(lambda: self.now)
        self.pcm = b"\x01\x02" * 160

    def test_claim_once_and_scope_history_to_conversation(self):
        token = self.store.put(self.pcm, "metadata")
        turn = self.store.claim(token, "one")
        self.assertIs(self.store.history(token, "one"), turn)
        self.assertIsNone(self.store.history(token, "two"))
        with self.assertRaises(ValueError): self.store.claim(token, "one")

    def test_pending_expiry_uses_monotonic_time(self):
        token = self.store.put(self.pcm, None)
        self.now += r.PENDING_TTL
        with self.assertRaises(ValueError): self.store.claim(token, "one")

    def test_consumed_history_expires_and_releases_pcm(self):
        token = self.store.put(self.pcm, None)
        self.store.claim(token, "one")
        self.now += r.PENDING_TTL + 1
        self.assertIsNotNone(self.store.history(token, "one"))
        self.now += r.HISTORY_TTL
        self.assertIsNone(self.store.history(token, "one"))
        self.assertEqual(len(self.store.turns), 0)

    def test_pending_inputs_are_not_silently_evicted(self):
        tokens = [self.store.put(self.pcm, None) for _ in range(r.MAX_TURNS)]
        with self.assertRaises(ValueError): self.store.put(self.pcm, None)
        self.assertIsNotNone(self.store.claim(tokens[0], "one"))
        self.store.put(self.pcm, None)
        self.assertIsNone(self.store.history(tokens[0], "one"))
        self.assertEqual(len(self.store.turns), r.MAX_TURNS)

    def test_input_bounds_and_frame_alignment(self):
        for data in [b"", b"x", b"x" * (r.MAX_AUDIO_BYTES + 2)]:
            with self.assertRaises(ValueError): self.store.put(data, None)

    def test_wav_preserves_pcm_and_correct_format(self):
        token = self.store.put(self.pcm, None)
        with wave.open(io.BytesIO(self.store.claim(token, "one").wav())) as w:
            self.assertEqual((w.getframerate(), w.getnchannels(), w.getsampwidth()), (16000, 1, 2))
            self.assertEqual(w.readframes(w.getnframes()), self.pcm)

class TranscriptTests(unittest.TestCase):
    def test_recognized_input_is_bounded_and_has_real_text(self):
        self.assertEqual(r.normalize_transcript(" ciao "), "ciao")
        for value in [None, 7, "  ", "x" * 2001]: self.assertIsNone(r.normalize_transcript(value))

    def test_metadata_does_not_block_retry_but_house_tools_do(self):
        metadata = SimpleNamespace(tool_calls=[SimpleNamespace(tool_name="audio_input_text")])
        action = SimpleNamespace(tool_calls=[SimpleNamespace(tool_name="home_control")])
        self.assertFalse(r.external_tools_started([metadata], "audio_input_text"))
        self.assertTrue(r.external_tools_started([metadata, action], "audio_input_text"))

class LanguageTests(unittest.TestCase):
    def test_english_and_italian_inputs_and_recovery(self):
        for language in ("it-CH", "en-CA", "en-GB"):
            self.assertIn(language, r.INPUT_LANGUAGES)
            self.assertEqual(r.choose_language(language, ["en", "it"]), language[:2])
        for key in r.ERROR_MESSAGES:
            self.assertNotEqual(r.error_message(key, "it-CH"), r.error_message(key, "en-CA"))
            self.assertEqual(r.error_message(key, "en-GB"), r.error_message(key, None))

    def test_regional_and_base_italian_reach_both_backup_engines(self):
        self.assertEqual(r.choose_language("it-IT", ["en", "it"]), "it")
        self.assertEqual(r.choose_language("it", ["en-US", "it-IT"]), "it-IT")
        self.assertEqual(r.choose_language("it-IT", ["it", "it-IT"]), "it-IT")
        self.assertIsNone(r.choose_language("it", ["en-US"]))

class RetryTests(unittest.IsolatedAsyncioTestCase):
    async def test_success_does_not_call_backups(self):
        calls = []
        async def direct(): calls.append("direct"); return "answer"
        async def backup(): calls.append("backup"); raise AssertionError
        self.assertEqual(await r.run_routes([("audio", direct), ("stt", backup)], lambda: True, lambda *x: None), "answer")
        self.assertEqual(calls, ["direct"])

    async def test_exact_order_and_identical_audio_on_every_fallback(self):
        pcm = bytes(range(256)) * 32
        calls = []
        async def attempt(name, fail):
            received = b"".join([chunk async for chunk in r.replay(pcm)])
            calls.append((name, received))
            if fail: raise OSError("unavailable")
            return "answer"
        result = await r.run_routes([
            ("google_audio", lambda: attempt("audio", True)),
            ("google_stt", lambda: attempt("stt", True)),
            ("whisper", lambda: attempt("whisper", False))], lambda: True, lambda *x: None)
        self.assertEqual(result, "answer")
        self.assertEqual([x[0] for x in calls], ["audio", "stt", "whisper"])
        self.assertTrue(all(audio == pcm for _, audio in calls))

    async def test_retry_is_blocked_after_a_tool_may_have_run(self):
        calls = []
        async def first(): calls.append("first"); raise OSError()
        async def second(): calls.append("second")
        with self.assertRaises(r.RetryBlocked):
            await r.run_routes([("first", first), ("second", second)], lambda: False, lambda *x: None)
        self.assertEqual(calls, ["first"])

    async def test_cancellation_does_not_start_a_backup(self):
        calls = []
        async def first(): raise asyncio.CancelledError
        async def second(): calls.append("backup")
        with self.assertRaises(asyncio.CancelledError):
            await r.run_routes([("first", first), ("second", second)], lambda: True, lambda *x: None)
        self.assertEqual(calls, [])

    async def test_whole_turn_has_a_deadline(self):
        async def stuck(): await asyncio.Event().wait()
        with self.assertRaises(TimeoutError):
            await r.run_routes([("stuck", stuck)], lambda: True, lambda *x: None, timeout=.01)

    async def test_all_failures_are_explicit(self):
        async def fail(): raise ValueError()
        with self.assertRaises(r.RoutesExhausted):
            await r.run_routes([("a", fail), ("b", fail)], lambda: True, lambda *x: None)

@dataclass
class FakePart:
    text: str | None = None
    inline: bytes | None = None

class ProxyTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.store = r.TurnStore()
        self.token = self.store.put(b"\x01\x02" * 100, None)
        self.turn = self.store.claim(self.token, "one")
        self.sent = []
        self.histories = []
        async def send(message, **kwargs): self.sent.append(message); return "stream"
        def create(**kwargs): self.histories.append(kwargs.get("history")); return SimpleNamespace(send_message_stream=send)
        self.original = SimpleNamespace(aio=SimpleNamespace(chats=SimpleNamespace(create=create)))
        self.proxy = r.AudioClientProxy(self.original, self.store, "one", lambda data: FakePart(inline=data), lambda text: FakePart(text=text))

    async def test_original_audio_reaches_model_and_tool_results_are_unchanged(self):
        chat = self.proxy.aio.chats.create(history=[])
        self.assertEqual(await chat.send_message_stream([self.token]), "stream")
        self.assertEqual(self.sent[0][0], r.AUDIO_PROMPT)
        self.assertEqual(self.sent[0][1].inline, self.turn.wav())
        tool_result = FakePart(text=None)
        await chat.send_message_stream([tool_result])
        self.assertEqual(self.sent[1], [tool_result])
        self.assertFalse(hasattr(self.original.aio.chats, "store"))

    async def test_followup_history_contains_audio_without_mutating_ha_history(self):
        part = FakePart(text=self.token)
        message = SimpleNamespace(role="user", parts=[part])
        self.proxy.aio.chats.create(history=[message])
        transformed = self.histories[0][0]
        self.assertEqual(transformed.parts[0].text, r.AUDIO_PROMPT)
        self.assertEqual(transformed.parts[1].inline, self.turn.wav())
        self.assertIs(message.parts[0], part)
        self.assertEqual(part.text, self.token)

    async def test_only_first_model_call_is_constrained_to_transcript_metadata(self):
        configs = []
        async def send(message, **kwargs): configs.append(kwargs.get("config")); return "stream"
        self.original.aio.chats.create = lambda **kwargs: SimpleNamespace(send_message_stream=send)
        original = SimpleNamespace(mode="auto")
        proxy = r.AudioClientProxy(self.original, self.store, "one", lambda data: data, initial_config=lambda config: SimpleNamespace(mode="metadata_only"))
        chat = proxy.aio.chats.create(config=original, history=[])
        await chat.send_message_stream([self.token])
        await chat.send_message_stream(["tool result"])
        self.assertEqual([config.mode for config in configs], ["metadata_only", "auto"])
        self.assertEqual(original.mode, "auto")

    async def test_other_conversations_cannot_receive_another_users_audio(self):
        proxy = r.AudioClientProxy(self.original, self.store, "two", lambda data: FakePart(inline=data))
        await proxy.aio.chats.create(history=[]).send_message_stream([self.token])
        self.assertEqual(len(self.sent[0]), 1)
        self.assertNotIn(self.token, self.sent[0][0])

if __name__ == "__main__": unittest.main()
