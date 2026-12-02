# Deskview Direct Audio

This optional Home Assistant integration forwards each completed voice utterance as
inline WAV audio to the Gemini conversation agent selected by the administrator. It skips a
separate transcription request on the primary path. It uses the existing Gemini
model, API client, prompt and guarded MCP tools. The same model reports its recognized input through a read-only metadata tool
before answering or calling any house tool. This supplies the HA history and a
per-turn event to the native display and automatic memory; it is not a separate
STT request. Speech output remains the existing pipeline TTS. This is audio understanding per utterance, not the Gemini Live API.

Routes are strictly ordered: original audio, the selected Google AI STT and conversation agent,
then the selected local Whisper and conversation agent. Whisper is already hosted by HA; no
speech model is installed on the Lenovo. Only the input recognition has a local
backup; the conversation model and configured voice still require their services.
A failed or empty transcript advances to the next route. Cancellation never retries.
Once a tool call has been emitted, failure returns an error instead of replaying a
possibly completed action. A 105-second whole-turn deadline fits the native 120-second original-audio
response window. The ordinary transcript pipeline keeps its existing timeout.
The primary allows 45 seconds for multi-tool replies; network failures normally
return earlier. Local Whisper has up to 20 seconds for recognition.

Original PCM stays in RAM only: at most six clips of60seconds/1.92MB each. Clips
are released in a finally block at the end of the turn; defensive expiry is90s
for pending input and15min for interrupted processing. Context uses the text
recognized by the audio model, rather than retaining earlier recordings. No audio file
is written or uploaded through the Files API. Clips are sent inline to Google only
when the configured route needs them. Each clip can be claimed once and processing
is scoped to its HA conversation ID. No new API key or Python dependency is added.

Set up through the HA config flow using the existing Gemini conversation entity,
Google STT entity and local Whisper entity. Use the new matching STT/conversation
entities in a dedicated pipeline, with the existing TTS. Keep the original pipeline
for rollback. Native Alfred filters the opaque audio handoff from its display and
memory input. `sensor.alfred_audio_route` reports the last route and result without
storing user speech or credentials. Never interpret a route in `trying` state as a
successful request. Version compatibility: Home Assistant Core2026.11.1.

Run dependency-free logic tests with
`python3 -m unittest discover -s integrations/tests -v`.

## Languages and entity selection

Choose your own conversation agent and both fallback engines from Home Assistant’s entity selectors. The input advertises Italian and English, including regional variants. Original-audio prompts preserve the spoken language. An unavailable route reports errors in the language of the request. The 0.2.1 routing tests cover regional fallbacks, distinct conversations, cancellation and retry suppression after a tool call.
