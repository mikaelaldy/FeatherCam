# Product

## Register

product

## Users

Solo creators and developers recording video on a Windows 10 laptop (OBS, Zoom, Discord, or browser tools) who want to use their Android phone's far superior cameras over USB or Wi-Fi without watermarks, subscription paywalls, or heavy background apps. They sit at a desk with recording lights and a live capture window open, framing their shot quickly and tweaking focus, exposure, lens, or zoom without fighting a cluttered utility window.

## Product Purpose

FeatherCam turns an Android phone into a lightweight, true-HD, watermark-free Windows 10 virtual webcam over USB or Wi-Fi. Success means:

- Opening the app drops you straight into your live viewfinder and essential camera controls with zero clutter.
- Connecting over USB or Wi-Fi, switching lenses (front, back wide, ultrawide, telephoto), locking focus/exposure, and toggling phone AMOLED Blackout Mode take a single confident click.
- The app keeps idle resource use low, disappears cleanly into the Windows system tray during recording, and recovers automatically from cable bumps or Wi-Fi drops without breaking downstream recording apps.

## Brand Personality

- **Three words:** Clear, modern, warm.
- **Voice & tone:** Friendly studio creator tool (inspired by Elgato Camera Hub and Loom) — approachable, calm, and immediately legible without talking down to the user or dressing up simple controls in jargon.
- **Emotional goal:** Effortless studio confidence. You open FeatherCam, see a crisp feed, dial in your framing in five seconds, and forget the tool is running while you record.

## Anti-references

- **2005 utility windows (DroidCam / dense grey checkbox walls):** Cramped form grids, raw unlabeled text boxes, inconsistent spacing, and harsh default OS chrome.
- **AI / gamer UI slop:** Glowing neon purple or cyan borders, gradient text, glassmorphic blur cards, floating cards nested inside cards, tiny tracked `ALL CAPS` eyebrow kickers above every section, decorative `01 / 02` prefixes, and fake "LIVE" telemetry badges.
- **Marketing bloat inside a utility:** No welcome heroes, upsell banners, or decorative illustrations competing with the live camera preview.

## Design Principles

1. **Viewfinder first, chrome second.** The live camera feed is the centerpiece of both the desktop window and the phone screen; controls frame it quietly without competing for attention.
2. **Earned familiarity over novelty.** Standard, immediately recognizable studio controls (connected segmented toggles for transport/presets, tactile sliders with live numeric readouts, clean switches for locks and torch) — never invented affordances or button walls.
3. **Calm, warm restraint.** A neutral glare-free studio dark backdrop keeps screen spill off the creator's face during recording, while one warm primary accent highlights only the active action and current selection.
4. **Honest status and graceful recovery.** Connection state, active transport, FPS, latency, decoder mode, and phone battery are communicated with plain, scannable tabular numbers and actionable guidance when a driver or cable is missing — never cryptic errors or dead frozen frames.
5. **Respect thermal and cognitive load.** Every surface stays tidy on compact windows and phone screens, minimizing to tray on desktop and dropping into pure `#000000` AMOLED Blackout Mode on Android when recording starts.

## Accessibility & Inclusion

- **Contrast:** WCAG AA minimum (`>= 4.5:1` for body and muted labels, `>= 7:1` for primary text, `>= 4.5:1` white text on saturated primary/danger fills).
- **Typography:** Sentence-case UI labels, tabular numbers (`tabular-nums`) for all live FPS/latency/bitrate/EV/zoom readouts so values never jitter, and no microscopic `< 12px` labels.
- **Interaction & motion:** Full keyboard navigation and visible focus rings on desktop; brisk state-only transitions (`150–200ms` ease-out) with zero decorative or idle looping motion; semantic status communicated via label + icon/shape, never color alone.


## Portrait recording

A creator can choose landscape or portrait on Windows, rotate the shot in quarter turns, and mirror or flip it. Auto holds the phone's startup orientation so moving the phone during a take does not change the output dimensions. The default webcam mode fits portrait into a landscape frame for typical call and recording apps. Native portrait requires a consumer that accepts custom DirectShow dimensions.

Acceptance includes matching portrait and landscape preview geometry, stable standby dimensions during reconnect, and readings from the live receiver for FPS, bitrate, and estimated latency.
