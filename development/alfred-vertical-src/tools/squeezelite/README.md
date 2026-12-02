# Squeezelite stdout bridge

The existing Squeezelite 2.0.0-1517 receiver feeds signed 16-bit stereo PCM into Alfred's mixer. Its supported-rate argument must be `-r 48000-48000`; `-r 48000` advertises all rates up to 48 kHz, while raw stdout carries no rate header. Keep `-a 16 -R qX` and the existing master-gain patch.

`output_stdout.c` adds monotonic pacing only when `HOME_COMPANION_MASTER_VOLUME=1`. A pipe can accept an initial burst much larger than an audio period. The scheduler accounts for time already spent in a blocking write, preserves fractional clock time and bounds catch-up after a long stall. The default unmanaged stdout path is unchanged. Source: Debian Squeezelite 2.0.0-1517+git20241227.262994a, original GPL notices retained.

Apply these two files to that existing source tree and rebuild with the existing build flags and libraries; no new device dependency. Host scheduler check:

```sh
cc -Wall -Wextra -Werror stdout-pace-test.c -o /tmp/stdout-pace-test
/tmp/stdout-pace-test
```

The body logs PCM throughput, exact zero-frame fraction and conversation/focus gates so stalls can be distinguished from explicit pauses. Expected PCM rate is 192000 bytes per second. These diagnostics do not record audio content.

The body now starts the receiver with `-b 256:4096` (KiB). Do not reduce the output buffer to 256 KiB: `decode_thread` reserves `process.max_out_frames * 8` bytes before decoding a resampled block. At 44.1 -> 48 kHz this can approach the entire smaller buffer. The decoder then sleeps for 100 ms between blocks while stdout fills the missing time with silence. A measured 3.628 s MA announcement took about 7 s before this change. Keep the stream buffer, PCM format, pacing and gain behavior unchanged. Diagnostic scripts and the isolated no-speaker regression are in `strumenti/alfred-audio-diagnostic` in the workspace.
