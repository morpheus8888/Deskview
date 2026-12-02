<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Touch-readable voice command guide

More → Voice commands displays the selected character's configured local grammar, including every alias and localized duration/time/percentage placeholder. It does not maintain an independent command list or depend on Home Assistant entities, accounts, household names or a music provider. The current runtime wake word stays visible above the guide. Opening or reading the guide never executes a command.

## Touch and layout

At the native 800×1280 portrait size, the page header stays at y=32, the wake word at y=128 and a short usage hint at y=212. The bounded text viewport is (64,292), 672×796. Command groups come first; slot examples, stop-word conditions and online/assistant explanations remain available at the end. All phrases wrap at the actual text width; long aliases and custom command groups are not discarded or ellipsized. Row headings explicitly start at y=0 above their aliases, avoiding implicit vertical centering in the row rectangle.

The guide uses a native Flickable with explicit content width and measured column height. Mouse-pointer drag panning is explicitly enabled because the fbdev touchscreen reports left-pointer events. The previous standard ScrollView disabled that input path. This change is local to the guide and does not alter input handling for other screens.

Fixed 208×72 Up/Down buttons at y=1144 advance by 700 px, retaining 96 px of overlap so a wrapped line remains readable across advances. Both buttons clamp at their respective ends and visibly disable there. A slim scrollbar outside the text column and a Start/percentage/End label show position. Header and action band stay outside the scrolling region. Back returns to More; reopening starts at the beginning.

## Installation behavior and verification

There is no new setup, preference, service or dependency. Italian and English retain the selected language and the installation's own character grammar. A missing/unreadable or empty grammar shows an explicit no-commands message and the general usage information; it does not invent recognized phrases. Other integrations can be unconfigured or offline without blocking this local guide. Existing grammar validation and runtime microphone/network requirements still apply. No account-specific state is introduced.

Native 800×1280 screenshot/touch checks use the same CompanionWindow as the installed application. Cases cover the real Italian and English grammars, an empty grammar and an unrelated synthetic character with long Unicode titles/many aliases. Checks reproduce pointer down/motion/up, reach the end with buttons, verify boundary clamping, return exactly to the beginning, exercise the real Back callback and reopen the guide. Release-level tests and live-device verification are recorded in the workspace current-state documentation; no physical speech or audio playback is required for this display-only change.
