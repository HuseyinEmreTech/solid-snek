---
version: 1
slug: "src-gui-rs"
primary_target: "src/gui.rs"
related_targets: []
---

# Surface brief: main window

Mode: Operate. Code-led, native egui window (no HTML). Audience: Linux users with Razer hardware on the desk in front of them. Job: pick a light effect and color, see it on screen, get it on the hardware. Constraints: only what the connected device supports; Turkish and English; fast start; no Razer logo or product photo.

The user picked direction 1 ("1 olsun güzel") from four sketches in `.impeccable/mocks/decision/`; `assigned.html` is the one picked. The product was renamed Solid Snek after the sketch was drawn. The sketch's "Tuşlar" tab is left out on purpose: key remapping has no window editor yet and a dead tab would lie.

## Direction contract

THESIS: The screen is the user's own keyboard, alone in dark space, lit by the same simulation that fills every effect tile with copper raster bars. Refuses the settings page made of cards beside a small device icon.

OWN-WORLD: Demoscene copper bars. Ground #120c2e, violet rail #2b1a86, panel #1b1244, ink #f3efff, yellow #ffe14a for the active tab and focus only, rainbow #ff2e63 #ff8a1e #ffe14a #35e08c #2bb8ff #8b5cff. Archivo, expanded for names. Flat fills, small radii.

STORY: The visitor recognises their device, clicks a striped tile, sees keyboard and hardware change together, trusts the screen.

FIRST VIEWPORT: 248 px rail at left with devices; device name and two tabs on top; the large keyboard centred in the stage; a full-width copper strip carrying its live colors; below it the panel with effect tiles in one row, then color, speed, direction and brightness. The tile is the primary action and applies at once.

FORM: Copper bar cracktro control deck, index 6 of the ordered list. SEED REFERENCE seed:89dd3239c3943967. Signature interaction: tile bars, copper strip and keyboard are one live signal; dragging brightness dims them all.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Open

Column-to-key map of the BlackWidow V4 is not verified on hardware. Key remap editor, profiles and tray are later work.
