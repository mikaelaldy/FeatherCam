---
name: FeatherCam
description: Friendly, glare-free studio camera controller for Windows 10 (egui) and Android (native Kotlin)
colors:
  primary: "#c94a00"
  primary-hover: "#da5a1d"
  accent: "#3daa6d"
  danger: "#c92f33"
  studio-bg: "#0c0c0c"
  studio-surface: "#171717"
  studio-raised: "#232323"
  studio-border: "#303030"
  ink: "#f0f0f0"
  muted: "#a1a1a1"
  on-fill: "#ffffff"
typography:
  title:
    fontFamily: "Segoe UI, Inter, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 600
    lineHeight: 1.25
    letterSpacing: "-0.015em"
  body:
    fontFamily: "Segoe UI, Inter, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.4
  label:
    fontFamily: "Segoe UI, Inter, system-ui, sans-serif"
    fontSize: "12.5px"
    fontWeight: 500
    lineHeight: 1.3
rounded:
  sm: "6px"
  md: "10px"
  lg: "12px"
  pill: "999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-fill}"
    rounded: "{rounded.sm}"
    padding: "8px 16px"
  button-primary-hover:
    backgroundColor: "{colors.primary-hover}"
    textColor: "{colors.on-fill}"
    rounded: "{rounded.sm}"
    padding: "8px 16px"
  button-secondary:
    backgroundColor: "{colors.studio-raised}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "8px 14px"
  button-danger:
    backgroundColor: "{colors.danger}"
    textColor: "{colors.on-fill}"
    rounded: "{rounded.sm}"
    padding: "8px 16px"
  segmented-track:
    backgroundColor: "{colors.studio-surface}"
    textColor: "{colors.muted}"
    rounded: "{rounded.sm}"
    padding: "3px"
  segmented-active:
    backgroundColor: "{colors.studio-raised}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "5px 10px"
  control-panel:
    backgroundColor: "{colors.studio-surface}"
    textColor: "{colors.ink}"
    rounded: "{rounded.md}"
    padding: "14px"
  input-field:
    backgroundColor: "{colors.studio-raised}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "7px 10px"
---

# Design System: FeatherCam

## 1. Overview

**Creative North Star: "The Warm Studio Monitor"**

FeatherCam borrows the calm, approachable clarity of creator tools like Elgato Camera Hub and Loom while respecting the physical reality of a recording desk: the app sits open beside OBS, Zoom, or a browser right in front of your face while you film. Its pure neutral dark canvas eliminates cool blue screen glare and lets the live camera feed command the window, while a single warm tally-amber accent gives every active control unmistakable warmth and tactility.

The system is strictly product-register and flat by default. Controls are grouped cleanly by spatial rhythm, subtle tonal steps, and quiet 1px hairlines rather than nested boxes. Both the Windows desktop `egui` window and the Android companion screen share this exact token set, spacing rhythm, and sentence-case clarity so switching between laptop and phone feels like operating two halves of one well-crafted camera.

This system explicitly rejects **2005 utility windows (DroidCam / dense grey checkbox walls)**, **AI / gamer UI slop** (glowing neon borders, purple gradients, glassmorphism, floating cards inside cards, tracked uppercase eyebrow kickers, fake telemetry badges), and **marketing bloat inside a utility**.

**Key Characteristics:**
- **Viewfinder-first layout:** Live 16:9 or 9:16 camera preview sits prominently at the top/center with clean 12px framing and zero overlay clutter.
- **Restrained warm accent:** Tally Amber (`#c94a00` / `oklch(0.575 0.175 42.0)`) covers at most 10% of the surface — reserved for primary actions, active sliders, and selected toggles.
- **Strict 3-step product type scale:** Title (`18px`), Body (`14px`), and Label (`12.5px`) in one crisp humanist/system sans family (`Segoe UI` on Windows, `Roboto`/system sans on Android) with tabular numerals for all live telemetry.
- **Native speed, zero gimmicks:** Fast 60fps preview updates when visible, zero texture uploads when minimized to tray, and instant `#000000` AMOLED Blackout Mode on Android.

## 2. Colors

Pure neutral studio darks (zero chroma) keep video color judgment accurate and prevent face glare, anchored by one warm burnt-amber primary and one semantic sage signal color.

### Primary
- **Tally Amber** (`#c94a00`, canonical `oklch(0.575 0.175 42.0)`): Primary CTA (`Connect` / `Start Streaming`), active slider track fill, active toggle fill, and active focus ring. Always paired with pure white text (`#ffffff`, `4.71:1` contrast).
- **Tally Amber Hover** (`#da5a1d`, canonical `oklch(0.625 0.175 42.0)`): Hover state for primary buttons and active interactive knobs.

### Secondary
- **Signal Sage** (`#3daa6d`, canonical `oklch(0.660 0.135 155.0)`): Strictly semantic — used only for live connected status dot (`USB` / `Wi-Fi`), active `D3D11VA` hardware acceleration indicator, and positive driver/connection confirmations (`6.68:1` on `studio-bg`).
- **Record Crimson** (`#c92f33`, canonical `oklch(0.550 0.190 25.0)`): Strictly semantic — used only for active `Disconnect` / `Stop` actions and real error banners (missing `UnityCapture` driver, missing `ffmpeg`, lost peer). Always paired with pure white text (`5.33:1` contrast).

### Neutral
- **Studio Matte** (`#0c0c0c`, canonical `oklch(0.155 0 0)`): Window background and pure viewfinder surround. Pure neutral `C = 0` so skin tones in the camera preview are never skewed by a tinted surround.
- **Control Slate** (`#171717`, canonical `oklch(0.205 0 0)`): Primary structural surface for the top connection bar, control rail/sections, and bottom telemetry bar.
- **Tactile Surface** (`#232323`, canonical `oklch(0.255 0 0)`): Interactive field backgrounds, inactive secondary buttons, slider troughs, and hovered menu rows.
- **Hairline Border** (`#303030`, canonical `oklch(0.310 0 0)`): 1px structural dividers separating major zones (header, preview, controls, telemetry) and subtle outlines on inputs.
- **Studio Ink** (`#f0f0f0`, canonical `oklch(0.955 0 0)`): Primary text, active headings, and live numeric values (`17.17:1` on `studio-bg`).
- **Muted Ink** (`#a1a1a1`, canonical `oklch(0.710 0 0)`): Field labels, secondary hints, and telemetry units (`7.57:1` on `studio-bg`, `6.94:1` on `studio-surface`).
- **AMOLED True Black** (`#000000`): Used exclusively on Android during **Blackout Mode** to turn off OLED pixels completely.

### Named Rules
**The One-Accent Rule.** Tally Amber is restricted to `<= 10%` of the visible window — primary connect/stream CTA, active slider fill, and active lock/toggle state. Never tint backgrounds, headings, or inactive borders with orange.

**The Pure-Neutral Surround Rule.** Neutral backgrounds and surfaces keep chroma strictly at `0.000`. Video color framing demands a color-neutral matte dark backdrop; never tint the background warm-beige or cool-navy.

**The White-On-Fill Rule.** Every saturated mid-luminance button or active pill (`Tally Amber`, `Record Crimson`) uses pure white text (`#ffffff`), never dark text.

## 3. Typography

**Primary Font:** `Segoe UI` (Windows desktop `egui`, loaded from Windows system font `C:\Windows\Fonts\segoeui.ttf` with fallback to bundled clean sans) / `Roboto` (Android system sans).  
**Character:** Single approachable sans-serif family across every control and readout — zero display-font ornament, zero third monospace font. All numeric readouts (FPS, latency ms, bitrate Mbps, EV bias, zoom `1.0x`, battery `%`) use fixed-width / tabular spacing so live telemetry never jitters horizontally.

### Hierarchy
- **Title** (`600`, `18px`, line-height `1.25`, tracking `-0.015em`): App wordmark (`FeatherCam`) in the header bar and Android top bar.
- **Body** (`400`–`500`, `14px`, line-height `1.4`): Primary buttons, dropdown items, control section titles, status messages, and device names.
- **Label** (`500`, `12.5px`, line-height `1.3`): Control field labels (`Lens`, `Format`, `Bitrate`, `Exposure`, `Zoom`), segmented toggle labels, and footer telemetry items.

### Named Rules
**The Sentence-Case Rule.** Every section title, button, toggle, and telemetry label uses sentence case (`Focus lock`, `Blackout mode`, `Back wide`, `1080p · 60 fps`). Tracked `ALL CAPS` eyebrow kickers are prohibited.

**The Three-Size Discipline.** Never introduce extra intermediate sizes or sub-`12px` micro-text. Differentiate section headers from field labels using weight (`600` vs `500`) and color (`Studio Ink` vs `Muted Ink`), not a 5-step size ladder.

## 4. Elevation

FeatherCam is **flat and tonal by default**. Visual hierarchy comes from three calibrated neutral steps (`#0c0c0c` matte canvas → `#171717` control rail → `#232323` interactive control) separated by `1px` `#303030` hairlines, with zero decorative drop shadows. On Android, the Blackout Mode overlay and floating bottom action bar use crisp opacity/solid fills rather than frosted glassmorphism.

### Named Rules
**The No-Nested-Boxes Rule.** Never place bordered cards inside bordered cards. Inside the desktop control area, separate groups (`Camera & format`, `Image & framing`, `Exposure & lens`) with `14px–16px` vertical whitespace and a single `1px` `#303030` horizontal hairline — not stacked card cages.

**The No-Ghost-Shadow Rule.** Never combine a `1px` border with a wide soft drop shadow on buttons or panels.

## 5. Components

Tactile, calm, and consistent across desktop (`egui`) and Android (native Views): modest rounded corners (`6px` controls, `10px–12px` preview/panels — never over-rounded `32px+` blobs), clear hover/active/disabled states, and zero button walls.

### Buttons
- **Shape:** Gently rounded corners (`6px` radius on desktop, `10px` on Android touch targets with minimum `48dp` height).
- **Primary (`Connect` / `Start camera`):** `Tally Amber` (`#c94a00`) fill, `#ffffff` 600-weight label, `8px 16px` padding. Hover shifts cleanly to `#da5a1d`.
- **Danger (`Disconnect` / `Stop`):** `Record Crimson` (`#c92f33`) fill, `#ffffff` label — appears only when an active stream/connection can be ended.
- **Secondary (`Refresh`, `Rotate 90°`, `Flip`, `Torch`, `Blackout`):** `Tactile Surface` (`#232323`) fill, `1px` `#303030` stroke, `Studio Ink` (`#f0f0f0`) text. When toggled active (e.g., `AF lock`, `AE lock`, `Torch`, `Mirror H`, `Blackout`), border and subtle fill shift cleanly to `Tally Amber` (`#c94a00` fill with white text for high-visibility states like `Blackout` / `Torch`, or crisp active segmented pill).

### Segmented Controls (Mode & Preset Selectors)
- Used instead of button walls for **Transport (`USB` / `Wi-Fi`)**, **Format presets (`1080p 30`, `1080p 60`, `720p 30`, `720p 60`)**, and **Transform toggles**.
- **Track:** `#171717` container with `1px` `#303030` border, `6px` radius, `3px` inner padding.
- **Selected segment:** `#232323` raised pill (or `#c94a00` for primary mode selection) with `#f0f0f0`/`#ffffff` semibold text.

### Sliders (`Bitrate`, `Exposure EV`, `Zoom`)
- **Style:** Clean `4px` `#232323` trough, `Tally Amber` (`#c94a00`) filled active range, crisp `14px` `#f0f0f0` circular thumb with subtle `1px` `#0c0c0c` ring.
- **Readout:** Inline right-aligned tabular readout on the same row as the label (`6.0 Mbps`, `+0.0 EV`, `1.5×`) — never buried inside a cramped numeric spinner box.

### Viewfinder Stage (Signature Component)
- **Container:** Full-width 16:9 aspect-preserved frame (`10px` radius on desktop, full-bleed on Android) over `#0c0c0c` matte background with a `1px` `#303030` subtle frame.
- **Empty / standby state:** Clean centered status message (`Waiting for phone` or `Reconnecting...`) with one actionable next-step hint (`Plug in USB or enter your phone's IP`) — never a blank black rectangle or spinning wheel.
- **Zero overlay junk:** Keep the video frame clean of decorative badges or fake `"REC"`/`"LIVE"` chrome.

### Telemetry Footer Strip (Desktop)
- Single calm horizontal status bar anchored at the bottom (`#171717`, `1px` top `#303030` hairline, `32px` height):
  - Left: genuine semantic status dot (`#3daa6d` connected / `#a1a1a1` waiting / `#c92f33` error) + transport label (`USB` or `Wi-Fi`) + active decoder (`D3D11VA` or `CPU`).
  - Right: clean tabular values separated by `·` (`30 fps · 28 ms · 6.1 Mbps · 84%`).

### Inline Driver / Binary Guidance Banner
- When `UnityCaptureFilter64.dll` is not registered or `ffmpeg`/`adb` is missing, display a single clean inline banner at the top of the control pane (`#171717` surface with `1px` `#c92f33` full border — never a thick colored left stripe!) showing the exact one-line fix and a `Copy command` button.

### Android AMOLED Blackout Overlay (Signature Component)
- Single tap turns the entire screen true `#000000`, dims backlight to `1%`, detaches the local camera preview surface to minimize heat, keeps `FLAG_KEEP_SCREEN_ON`, and displays only a faint low-luminance hint (`Double-tap to wake`, `#3a3a3a`) that fades quietly after 3 seconds.

## 6. Do's and Don'ts

### Do:
- **Do** open directly into the live viewfinder and active controls on both desktop and Android, keeping the top connection bar on one compact line.
- **Do** load crisp native sans-serif typography (`Segoe UI` on Windows `egui`, `Roboto` on Android) and enforce the 3-size scale (`18px` / `14px` / `12.5px`) with sentence-case labels.
- **Do** use Tally Amber (`#c94a00`) with pure white text (`#ffffff`) on ≤10% of the viewport for primary actions and active selections.
- **Do** group desktop controls with `14px–16px` whitespace and `1px` `#303030` horizontal dividers instead of nested cards.
- **Do** use connected segmented controls for Transport (`USB` / `Wi-Fi`) and Presets (`1080p 30`, `1080p 60`, `720p 30`, `720p 60`) rather than walls of separate bordered buttons.
- **Do** show honest, actionable empty and error states (missing driver, waiting for USB/Wi-Fi, reconnecting) with one-click recovery where possible.

### Don't:
- **Don't** build **2005 utility windows (DroidCam / dense grey checkbox walls)** — avoid default unstyled `egui` dark-grey widgets, raw `DragValue` number boxes without units, or misaligned tables.
- **Don't** add **AI / gamer UI slop** — zero neon purple/cyan accents, zero gradient text, zero glassmorphic blur cards, zero fake `"LIVE"` badges, and zero `01 / 02` decorative numbering.
- **Don't** put tiny tracked `ALL CAPS` eyebrow kickers above every control section.
- **Don't** use colored side-stripe borders (`border-left` > 1px) on alerts or status banners; use a clean full `1px` border instead.
- **Don't** nest bordered cards inside bordered cards or over-round panels past `12px` radius.
- **Don't** tint the dark studio background warm-beige or cool-navy; keep neutral surfaces at `chroma = 0` so camera color framing stays truthful.


## Responsive studio

Android stacks the viewfinder above the camera controls in portrait. In landscape the camera controls sit in a scrollable 216 dp rail beside the viewfinder. Settings opens the lens picker, supported focus and exposure controls, zoom, torch, and connection instructions. The IP address remains one tap to copy and the QR code opens on demand. The foreground capture service owns the session while Android recreates the activity and attaches a new preview surface.

Windows keeps the inspector beside the preview from 820 logical pixels wide and below it at narrower widths. The viewfinder toolbar offers Fit, Fill, and fullscreen. F11 toggles fullscreen and Escape exits. Fit shows the full image. Fill crops only the on-screen preview.

## Orientation and webcam output

Camera2 and MediaCodec produce the sensor-oriented H.264 stream. Android uses its current display rotation for the local viewfinder. The phone also reports an optional output rotation based on the active lens and the display rotation captured at camera start. Windows Auto uses that suggestion when available. Manual orientation and rotation override it. Desktop rotation, mirror, and flip run on the decoded frame before it reaches either the preview or webcam.

UnityCapture passes frame dimensions through shared memory. Its advertised DirectShow modes are landscape and the consuming app chooses its own format and frame rate. Select a 16:9 mode for the compatibility canvas to preserve proportions. The stock driver can stretch to other aspect ratios. FeatherCam defaults to placing a rotated portrait image inside a landscape canvas with black bars. Enable native portrait only when the consumer can request the matching dimensions. Portrait passthrough disables driver resizing so an incompatible format produces a driver mismatch instead of a stretched image.

[UnityCapture source pinned by the installer](https://github.com/schellingb/UnityCapture/blob/3ed54c325e0ad71afcf4f246c07e5e17b3d7f2d2/Source/UnityCaptureFilter.cpp)
