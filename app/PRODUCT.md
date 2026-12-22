# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

<!-- Platform note: this is a native Linux desktop window (Rust, egui/eframe), not a web page and not ios/android. "web" is the schema's nearest value; no HTML or CSS exists. -->

## Users

Linux users who own Razer hardware: keyboard, mouse, headset. They range from people new to Linux who never open a terminal to people who want every setting. Their main reason to open the window is lighting and color. DPI, battery, poll rate and key remapping are the next step, not the first.

## Product Purpose

One app that does on Linux what Razer Synapse does on Windows and what several separate Linux tools do today: lighting, DPI, power, key remapping, macros and Nari pairing. Success is that a person picks a color, sees on screen what the hardware will do, and the hardware does it.

## Positioning

The screen shows the user's own keyboard and mouse in the colors they are about to get. No account, no cloud, one small native program. Works offline.

## Operating Context

The hardware is on the desk in front of the user and answers at once, so the screen is always compared with the real light. The daemon (`org.linrazer` on the session D-Bus) does the device work; the window is useless without it and must say so in plain words. Wireless mice sleep and then cannot be read. Effect sync between devices is on by default and also copies brightness.

## Capabilities and Constraints

- Lighting: 14 effects, brightness per zone, one or two colors, speed, direction. Which of them exist depends on the device and zone.
- Per-key color: the daemon accepts rows of RGB (BlackWidow V4 is 8 rows by 23 columns). Proven on hardware by row; the column-to-key map for this keyboard is not verified yet.
- Mouse: DPI, up to five DPI stages, poll rate, idle time 1-15 min, low battery threshold 5-25 %, battery.
- Keyboard: poll rate, game mode.
- Key remapping and macros run as a separate loop, from the command line for now.
- Nari pairing sends commands but the headset never confirms.
- The daemon returns the stored brightness, not a measured one. Some values cannot be read while a device sleeps.
- Undecided: profiles, per-game profiles, tray icon.
- Must start fast and stay light. No web view.

## Brand Commitments

- Name: Solid Snek.
- Not affiliated with Razer. The Razer logo and product photos are not ours to ship.
- Languages: Turkish and English, chosen from the system language. English is the fallback for everyone else.

## Evidence on Hand

- Hardware for real tests: BlackWidow V4, Cobra Pro (wireless), Nari Essential.
- No users, reviews, downloads or benchmarks exist yet. None may be invented.

## Product Principles

1. Show the result before asking for the decision: what is on screen is what the hardware will do.
2. Lighting first; everything else is one step away, never in the way.
3. Offer only what the connected device can do.
4. Say what is not known: a sleeping mouse, an unconfirmed pairing.
5. Plain words for people new to Linux; full range for people who want it.

## Anti-goals

The user named four things that must not come back: a cheap, dated look; slowness; not seeing the result; clutter.
