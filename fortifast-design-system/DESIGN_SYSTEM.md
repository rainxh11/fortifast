# FortiFast — Cyan Tactical

**Design system v1.0 · Rust / GPUI desktop · Dark only**

![Selected design reference](preview/selected-reference.png)

This is the selected compact, landscape FortiFast interface: nearly black navy, electric cyan outlines and controls, white text, lime-green connection status, asymmetric angular geometry, and a three-column layout. There is exactly one appearance; no light mode, system appearance setting, or theme switch. The selected screenshot is preserved unchanged. Its gray and white outlines are intentionally standardized to the primary cyan in the implementation specification below.

The reference is a design concept rather than a live application. All profile names, server addresses, IP addresses, transfer totals, and time values shown are illustrative. This document specifies how to turn the concept into a working UI. All dimensions and color values are proposed production tokens, not exact measurements of the small reference image.

## 1. Visual direction

- Compact desktop utility, not a website or a full-screen dashboard.
- Flat opaque fills, crisp 1 dp outlines, no gradient, bloom, glass, texture or blurred shadows.
- **Every structural border uses `primary` (#00D9FC)**, including the shell, profile list container, cards, statistics panel, input fields, and outlined buttons. Use the same hue at lower opacity for secondary borders if necessary (35–60%); use full opacity on active controls and the outer frame. Never substitute gray, green or red for a structural border. Status colors are confined to status text, icons, indicators and semantic button fills.
- The approved screenshot uses diagonal cut corners, not large rounded rectangles. Adopt a top-left and bottom-right chamfer on the outer shell and main panels; top-right and bottom-left remain square. Use restrained 4–6 dp rounding only on small profile rows and button corners where shown. Do not introduce pills or universally rounded cards. If true curves are desired instead of cuts on inner controls, use only top-left and bottom-right radii.
- Three short cyan parallelograms at the lower-right of the window are an optional decorative brand motif. They must not obstruct resizing or input.
- Logo: approved blue FF shield, white “Forti” and cyan “Fast” in the titlebar. The connected tray icon is green with a check mark.

## 2. Semantic color palette

All RGB values are sRGB. `border` aliases `primary`. Do not hardcode colors in components; use these shared tokens. Color alone must never convey state.

| Token | Hex | Purpose |
|---|---|---|
| `background` | `#09131E` | Window foundation |
| `titlebar` | `#0F1E2B` | Header |
| `sidebar` | `#0C1824` | Navigation rail |
| `panel` | `#142433` | VPN rows and controls |
| `panel_hover` | `#1B3041` | Hover surface |
| `panel_active` | `#142C36` | Selected or active surface |
| `stats_background` | `#000B17` | Connection summary panel |
| `primary` | `#00D9FC` | Cyan accents, structural outlines, navigation selection |
| `primary_hover` | `#59E8FF` | Hover highlight |
| `primary_pressed` | `#00ABC9` | Pressed accent |
| `border` | `#00D9FC` | Alias of primary |
| `text` | `#F2F7FC` | Main text |
| `text_secondary` | `#B4C6D6` | Server addresses, protocol |
| `text_muted` | `#8296A9` | Version and low-emphasis text |
| `on_primary` | `#00131D` | Text and icons on filled cyan |
| `success` | `#76F53C` | Connected status and chip |
| `success_background` | `#122B1E` | Optional subtle connected fill |
| `on_success` | `#0A2005` | Text on lime fill |
| `warning` | `#FFC857` | Connecting/reconnecting |
| `warning_background` | `#342A15` | Warning details surface |
| `danger` | `#FF6478` | Connection failure and destructive actions |
| `danger_background` | `#321B27` | Error details surface |
| `offline` | `#93A5B5` | Offline marker |
| `disabled` | `#526476` | Disabled text/icon only |
| `focus` | `#FFFFFF` | Keyboard focus inner ring |
| `brand_deep_blue` | `#0848A5` | Original shield dark blue |
| `brand_fast_blue` | `#008DF5` | Original shield bright blue |
| `shadow` | `#000000` | Optional shell shadow; not a structural border |

### State rules

- Active navigation: solid cyan fill, dark text and icon.
- Inactive navigation: transparent, white or secondary text; hover uses panel_hover.
- Connect: cyan outline and cyan triangle icon, white label. Hover may use cyan fill with on_primary text. Keep width stable.
- Connected: lime-filled status chip with dark label and a lime indicator dot. The chip is not a second connection button. Expose Disconnect in the connected row as an adjacent compact stop control or reveal it in the connected chip's context menu; a direct visible action is preferable. An active statistics header also includes Disconnect when space allows.
- Disconnect: outlined cyan button with stop/unplug icon and a clear label; do not use a red border. Reserve red text for errors and destructive operations.
- Connecting: amber icon + “Connecting…”; expose Cancel. Reconnecting uses the same amber treatment.
- Error: red icon and concise error text, retry action in cyan. Provide details in Logs; avoid exposing credentials.
- Offline: slate dot + accessible “Disconnected” state; the reference omits the text to save space, but screen readers and tooltips must retain it.

## 3. Typography

**Inter** is the recommended Google Font, chosen for its compact, neutral technical appearance and legibility in small desktop UI. The header wordmark is a separate outlined asset, not live text. Use Inter weights 400, 500, 600 and 700; enable tabular numbers (`tnum`) for counters and time if the pinned GPUI version supports font features. Otherwise use a fixed-width fallback for numbers or keep numeric columns fixed width.

Google Fonts: https://fonts.google.com/specimen/Inter  
Upstream: https://github.com/rsms/inter  
License: SIL Open Font License 1.1. Obtain the font from the official source and retain its license when bundling it. Font binaries are not included in this archive. Embed/register them locally at startup, never fetch them at runtime.

| Element | Size (logical px) | Weight |
|---|---:|---:|
| FortiFast wordmark (if rendered as text) | 22 | 700 |
| Profile name / active profile header | 15 | 700 |
| Navigation / primary button | 13 | 600 |
| Server address / protocol | 12 | 400 |
| Network statistic value | 14 | 600 |
| Secondary state text | 12 | 500 |
| Footer / version | 11 | 400 |
| Settings section title | 16 | 700 |

Default body 13 px, line height 18 px. Use mixed-case labels as shown, no all-caps unless needed for a short technical label. Avoid excessive letter spacing. Scale via OS DPI, using logical pixels; do not assume 1:1 physical pixels.

## 4. Layout anatomy

```text
┌─ FortiFast ──────────────────────────── [+] [−] [□] [×] ┐
│ [gear]                                                   │
│ ┌──────────────┬─────────────────────────┬──────────────┐ │
│ │ VPN          │ ● NETCOM    [Connected] │ NETCOM       │ │
│ │ Profiles     │   vpn... · IPsec         │ ✓ Connected  │ │
│ │ Logs         │ ○ Office VPN [Connect]  ├──────────────┤ │
│ │ Settings     │ ○ Remote Access [Connect]│ ◷ 01:24:36   │ │
│ │              │                         │ ↓ 128.4 MB   │ │
│ │ v0.1.0       │                         │ ↑ 24.8 MB    │ │
│ │              │                         │ ▣ 10.10.50.12│ │
│ └──────────────┴─────────────────────────┴──────────────┘ │
└───────────────────────────────────────────────────── /// ┘
```

The ASCII sketch shows structure, not exact geometry; use the attached preview as the visual reference.

### Window and titlebar

- Default 780 × 330 dp, min 690 × 290 dp; custom header 46 dp. The screenshot's extreme width-to-height ratio is retained in spirit, but the proposed sizes accommodate readable text and click targets.
- Header: settings shortcut at left, horizontal wordmark beside it, then spacer, Add profile (+), minimize, maximize/restore, close. Settings shortcut and sidebar Settings may share the same route. The titlebar drag region excludes all interactive controls.
- Outer chamfers: 12 dp, upper-left and lower-right; other corners square. If the OS requires a rectangular surface, paint the clipped shape inside an opaque background and keep standard resize hit targets. True shaped/transparent native windows are not guaranteed by GPUI.
- Use an SVG/vector path for chamfered border and fill, or the pinned GPUI path API. Do not emulate a cut by simply overlaying a black triangle on a differently colored parent. Render the path once per changed layout and keep it noninteractive.

### Left navigation

Fixed 158 dp rail: VPN, Profiles, Logs, Settings. Active VPN tab has cyan background with dark icon/text and a clipped lower-right corner. Footer version anchored to lower-left. Navigation destinations have the same compact dark theme:

- VPN: saved configuration rows and current session statistics.
- Profiles: add/edit/duplicate/delete, optional search, protocol and endpoint fields. Confirm destructive deletion; do not delete a live profile without disconnecting first.
- Logs: scrollable timestamp / severity / message rows, filter, copy sanitized logs and clear action.
- Settings: grouped fields for startup, auto-connect/reconnect, tray behavior and diagnostics. No appearance selector.

### Center profile list

Flexible-width container with cyan outline, padding 12 dp and 8 dp row gaps. Scroll only this region when profiles exceed available height. Each row has a compact dot, name and secondary endpoint/protocol, with trailing fixed-width status/action. Use ellipsis on long labels, expose full value via tooltip, and never truncate Connect/Disconnect. Editing and deletion belong in Profiles or a row context menu to keep the VPN view clean. Keep keyboard focus visible. Support empty state with Add profile action.

### Right statistics panel

Fixed 212 dp width in default layout, aligned to top of list; header includes current profile name, lime check and Connected label. Below a cyan divider use icon/value rows in this order, matching the approved image:

| Row | Example | Meaning |
|---|---|---|
| Duration | `01:24:36` | Elapsed connected session time |
| Received | `128.4 MB` | Total bytes received during session |
| Sent | `24.8 MB` | Total bytes sent during session |
| Tunnel IP | `10.10.50.12` | Assigned tunnel address, not public IP |

Use a monotonic clock for elapsed time; keep leading zeroes and allow hours beyond 24. Choose decimal units (1 KB = 1000 B, 1 MB = 1000 KB) for the displayed KB/MB/GB; do not mix with binary KiB/MiB. Counter resets on a new connection; if an underlying counter wraps or resets, handle it without producing negative totals. Update at most once per second. Show rate only if an optional detail view is requested. When offline, keep the same panel width and show “No active connection” with muted dashes, not stale numbers. On narrow windows, move the stats below the profile list (consistent with the original mOTP-inspired requirement) rather than clipping data; increase min height in that layout.

## 5. Component metrics

| Metric | Logical px / dp unless noted |
|---|---:|
| `window_default_width` | 780 |
| `window_default_height` | 330 |
| `window_min_width` | 690 |
| `window_min_height` | 290 |
| `titlebar_height` | 46 |
| `sidebar_width` | 158 |
| `stats_width` | 212 |
| `footer_height` | 26 |
| `padding` | 12 |
| `gap` | 8 |
| `profile_row_height` | 58 |
| `control_height` | 32 |
| `control_min_width` | 32 |
| `border_width` | 1 |
| `active_border_width` | 2 |
| `corner_chamfer` | 12 |
| `corner_radius` | 6 |
| `focus_width` | 2 |
| `icon_size` | 16 |
| `animation_ms` | 120 ms |
| `stats_refresh_ms` | 1000 ms |

Spacing scale: 4, 8, 12, 16, 24. Use 32 dp minimum control hit target, even for 16 dp glyphs. The cyan focus ring must remain distinguishable from ordinary borders: use a 2 dp white inner ring, not just another cyan line. For secondary outlines use cyan with alpha; active panel/keyboard selection use 2 dp. Do not rely on border changes alone.

## 6. Interaction and state

Model connection state separately from saved profile definitions. The screenshot shows one active tunnel and two offline profiles; assume one simultaneous tunnel for this design unless the backend explicitly supports more. When switching profiles, require orderly disconnect/reconnect; prevent conflicting actions and disable the selected row during transitions. Never display Connected until the VPN backend confirms tunnel establishment. Report authentication failure, network loss, and unexpected disconnect clearly; do not report successful connections from a UI timer.

| State | Indicator | Primary action | Stats |
|---|---|---|---|
| Disconnected | Slate | Connect | Empty |
| Connecting | Amber + text | Cancel | Empty |
| Connected | Lime + check | Disconnect | Live |
| Reconnecting | Amber + text | Cancel | Mark values stale or hide |
| Disconnecting | Amber + text | Disabled | Stop refresh after teardown |
| Failed | Red + error text | Retry | Empty |

- Hover transition 120 ms if useful; no permanent animation loop, glow or spinner when hidden. Honor reduced motion preferences where available.
- Tab order: header, navigation, profile list, row action, statistics action. Enter/Space activate focused controls. Escape closes dialogs (not an active tunnel). Accessible names for glyph-only buttons, explicit labels for state and confirmation dialogs.
- Close-to-tray can be enabled by default if documented; provide explicit Quit in the tray menu. Confirm before quitting with an active tunnel if that stops it. Keep background tunnel lifetime independent from UI visibility.
- Tray menu: Open FortiFast, Connect (profiles submenu), Disconnect (when active), Quit. Use the green check tray icon only after backend confirms connected. Reconnecting uses the amber clock; failure uses red exclamation. Set meaningful tooltip text, such as `FortiFast — Connected to NETCOM`.

## 7. GPUI implementation guidance

Use `tokens/theme.rs` as a version-independent source of truth. It contains raw RGB constants and logical pixel dimensions; `tokens/theme.json` is the equivalent portable machine-readable representation. Integrate with the version of GPUI already pinned in FortiFast. For example, map `color::PRIMARY` to GPUI's `rgb(color::PRIMARY)` and `metric::GAP` to `px(metric::GAP)` if these helpers exist in your version. This package does not pin or compile a GPUI dependency and does not include a runnable UI.

Recommended modules:

```text
src/ui/
  theme.rs             # token adapter / Inter setup
  assets.rs            # embedded SVG, PNG, icon registry
  shell.rs             # titlebar, navigation, viewport
  components/
    button.rs
    vpn_profile_row.rs
    connection_stats.rs
    status_indicator.rs
    chamfered_panel.rs
  pages/
    vpn.rs
    profiles.rs
    logs.rs
    settings.rs
  tray.rs
```

Use a flex row for the content area: fixed sidebar, flexible list, fixed stats. Keep the footer version in the sidebar. Define reusable components for outlines, button states, row layout, and the chamfer path. A fixed theme struct or static constant is sufficient; do not implement a theme manager or light/dark toggle. Embed SVG and font assets with Rust `include_bytes!` or your existing GPUI asset provider, and register font bytes once. Keep the SVG source for scalable rendering and use ICO files for native Windows window/tray APIs. Verify actual platform behavior against the chosen GPUI revision.

Subscribe to backend events for state changes. Batch statistics changes and request a UI redraw at 1 Hz while the window is visible. If hidden, stop UI refresh (keep VPN service and necessary backend counters alive). Avoid polling state in a render function or performing network I/O on the UI thread. Use stable profile IDs for view identity; credentials must never appear in logs, stats, error screenshots or tooltips.

## 8. Asset catalog

![Asset preview](preview/asset-preview.png)

| Location | Contents |
|---|---|
| `branding/emblem.svg`, `.png` | Simplified, editable FF shield; transparent PNG at 1024 px |
| `branding/wordmark-dark.svg`, `.png` | Horizontal white/cyan wordmark, intended for this UI |
| `branding/wordmark-light.svg`, `.png` | Optional alternate logo for external white backgrounds; **not** a light UI theme |
| `branding/originals/` | Original selected artwork, prior standalone and connected logos, prior horizontal version (the latter has glow; not recommended for the new UI) |
| `icons/app/` | Application icon SVG, transparent PNG sizes and Windows multi-resolution ICO |
| `icons/tray/` | Disconnected, connected, connecting and error; SVG, PNGs and multi-resolution ICOs |
| `icons/ui/` | Original compact SVG glyphs with explicit cyan stroke, intended for tinting as needed |
| `preview/selected-reference.png` | Exact user-selected screenshot |
| `preview/original-collage-crop.png` | Same concept cropped from original generation at its native resolution |
| `preview/selected-reference-3x.png` | Enlarged reference for convenience; not new design or added detail |
| `preview/asset-preview.png` | Visual QA sheet for wordmark and tray assets |
| `tokens/` | JSON and Rust design tokens |

The clean SVG brand artwork is a simplified reconstruction of the approved logo, not a pixel-perfect trace; original generated PNGs are retained unchanged for fidelity. The wordmark has outlined glyphs so the logo does not depend on installed fonts. Transparent PNG exports are RGBA. ICOs include 16, 20, 24, 32, 40, 48, 64, 128 and 256 px sizes. Tray state glyphs have been visually inspected at 64 and 16 px, but native Windows taskbar rendering must be tested on actual OS scaling settings. FortiFast should not imply official Fortinet affiliation; consider trademark review before public distribution.

## 9. Acceptance checklist

- [ ] Single permanent dark mode; no appearance selector.
- [ ] All structural borders cyan, including buttons and outer frame.
- [ ] Compact horizontal three-column layout and diagonal corner styling.
- [ ] Inter locally registered; numbers remain stable when updated.
- [ ] Connect/Disconnect/Cancel/Retry accessible and driven by real backend state.
- [ ] Correct traffic counters, elapsed time and assigned tunnel IP; no stale session data offline.
- [ ] Green tray icon with check when connected; amber/red states match real status.
- [ ] No credentials or sensitive connection data in exported logs.
- [ ] Test keyboard navigation, long profile names, empty profiles, multiple profiles, high DPI, resize and tray behavior.
- [ ] Validate platform-specific GPUI APIs and native titlebar/resize behavior.
