# Wake phrase and device name

Open Settings → Wake phrase. Pick a model and press **Save and restart**. The
phrase and its device name take effect together after the satellite restarts.
The device advertises the name through Wyoming and uses it for media receivers
that use the satellite's default name. Explicit receiver names and the system
hostname are independently configured. Home Assistant stores names already
assigned in its registry, so an existing integration may keep its saved label.
Existing Assist pipelines, history and memories remain available.

A fresh installation starts with its configured model and name. Choose
**Default model** to return to them. The choice is stored on this physical
device in its state directory and applies even while Home Assistant is offline.
If its selected model is missing or cannot be initialized, the device starts
with its configured model so Settings stays reachable.

## Install an owner's model collection

Download streaming INT8 **microWakeWord v2** models from a source whose terms
permit the intended use. Each model is a TFLite file and a JSON manifest.
Import on an installed device by copying the two files into
`/var/lib/home-companion/wakewords/<id>/` with read and directory access for
the `home-companion` service user. Use a distinct ID of letters, digits,
underscores or hyphens and name the manifest `<id>.json`. Put the local
TFLite filename in the manifest's `model` field. Provide `device_name` to
set the device's display name, or omit the key to use
the complete wake phrase. Reopen Settings to see the installed models.
The app validates the model before saving the choice. Models may be trained
in any language. For Italian, use a source that identifies the training
voices as Italian. Speak the chosen phrase in a quiet room and again with
typical background noise to check it on your device.

Downloaded personal models belong in device state and outside public releases.
The installed character's stop words continue working independently.

## Verification

The settings test checks that navigation populates the catalog and that
only Apply saves the selection. Two synthetic installations check persistence
and isolation, including removal of a selected model. The 27 November 2026
Lenovo release initialized all 12 private model packages on ARM64 and
verified two independent model/name pairs using Wyoming. Recognition with a
live microphone was outside those checks.

A community model and a bundled model may respond differently to similar
phrases. Compare replacements with the current model on the same
representative recordings with `home-companion wake-test --config FILE`.
Set `[wake_word].model` in that test configuration to the manifest under
test. Before switching on the device, compare detection counts for the
intended phrase and test a real speaker after the switch. To retain a
bundled phrase under a chosen display name, import a copy of its bundled
manifest and TFLite file using the same owner-managed model layout.
