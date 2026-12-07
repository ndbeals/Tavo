# Prompts, round 8: inheritance view on Profiles (4 prototypes)

Fresh `generate_screen_from_text`, one per concept; each prompt is the shared frame plus one concept section.

## Shared frame

A small native Windows desktop app that configures a Logitech G502 LIGHTSPEED gaming mouse: dense, quiet and utilitarian, like a code editor's settings window, in a deep midnight Tokyo Night theme. This screen is the **Profiles** page with the profile "Shooter" selected. The goal of this screen: make it obvious at a glance which settings Shooter sets itself, which it inherits, from which profile, and what an override replaces.

**Constraints:** show only what is listed below; no invented features beyond what is listed. No avatar, notifications, help menu, extra search, firmware update, cloud sync, sharing, import/export or web-page chrome. Desktop window 1280 x 760, everything visible without page scrolling.

**Colours (use exactly):** background Midnight Ink (#1a1b26); title bar and sidebar Deeper Night (#161720); borders and panels Storm Slate (#292e42); selected rows Dusk Highlight (#2C3045); primary text Moonlit Lavender (#c0caf5); secondary text Faded Comet (#565f89); accent Periwinkle Signal (#7aa2f7). Inter for text, JetBrains Mono for values. 6px corners, flat, hairline borders, 28px compact controls.

**Source colour coding (used everywhere in the main panel):** Shooter (set here) = Periwinkle #7aa2f7; Games (parent) = Glacier Cyan #7dcfff; Default (grandparent) = Faded Comet #565f89.

**Frame:**
1. **Title bar (34px):** "tavo" left; minimise / maximise / close right.
2. **Sidebar (200px):** "G502 LIGHTSPEED", battery "78%" green #9ece6a "· Connected"; page list with icons: Buttons, DPI & Report rate, Lighting, Macros, Profiles (selected).
3. **Page header:** title "Profiles", under it a green dot "Active now: Shooter (ExampleShooter.exe in focus)"; right: secondary "Scan for games", primary "+ New profile".
4. **Profile tree column (230px):** search box "Search profiles or apps", then tree: Default [fallback tag] 12 set; Desktop 4 set; Browser (child of Desktop) 2 set; Games 3 set; Shooter (child of Games, selected, green dot) 6 set; Strategy 5 set; Racing 4 set.
5. **Detail panel (the rest, about 850px):**
   - Row: "Name" input "Shooter", "Inherits from" select "Games", red ghost "Delete" at the right.
   - One single compact line: "Switches here for ExampleShooter.exe (in focus), Arena\ (while running)" with a ghost "Edit" link.
   - **The inheritance view (the main content, described below).**
   - Bottom bar: mono "On-board: slot 2 · saved 3 days ago", right: secondary button "Save to mouse" with an amber chip icon.

**Data (the chain is Default → Games → Shooter; Shooter has 17 settings: 6 set here, 2 from Games, 9 from Default):**
- Set by Shooter: G6 = DPI shift 400 (replaces Games: DPI shift 800); G9 = Macro "Reload burst" (nothing below); DPI stages = 800 / 1600 / 3200 / 6400 / 12000 (replaces Default: 400 / 800 / 1600); Default DPI = stage 2 (Default also has stage 2); Logo lighting = Breathing #FF6B6B (replaces Default: Fixed #7AA2F7); Lighting = on (nothing below).
- From Games: Report rate = 1000 Hz; DPI indicator lighting = Cycle.
- From Default: G1 Left click, G2 Right click, G3 Middle click, G4 Back, G5 Forward, G7 DPI previous, G8 DPI next, G10 Tilt right, G11 Tilt left.

## 28-inherit-a-layers

**Inheritance view: LAYER STACK** (like the Styles panel in browser dev tools, drawn as layers).
Three stacked bands, top wins: "Shooter · set here · 6", then "Games · 2 used", then "Default · fallback · 9 used". Each band has a 3px left edge and header in its source colour, and a thin upward connector between bands. Inside each band its settings are compact chips in a 3-column grid: "label  value" in mono. Values that a higher layer replaced are still shown in the lower band, struck through and dimmed, with a small note "replaced by Shooter" (Games band: G6 DPI shift 800; Default band: DPI stages 400 / 800 / 1600, Logo Fixed #7AA2F7, Default DPI stage 2). Chips in the Shooter band have a small "reset" action; chips in the lower bands have a small "override" action. Lighting values have a true-colour swatch.

## 28-inherit-b-matrix

**Inheritance view: CASCADE MATRIX** (a spreadsheet-like table).
Columns: "Setting" | "Default" | "Games" | "Shooter" | "". The three profile column headers are coloured by source, with small arrows between them showing the order of inheritance. One 24px row per setting, grouped under small section rows "BUTTONS", "DPI & REPORT RATE", "LIGHTING". In each row the winning value sits in its own profile's column as a filled pill tinted with that source colour; replaced values stay in their column struck through and dimmed; empty cells show a faint thin line flowing right from the winning column to the Shooter column, meaning "passed down". Last column: "reset" for rows set by Shooter, "override" for inherited rows. The table body scrolls inside the panel with a sticky header. Above the table a segmented control: All 17 (active) / Set here 6 / Inherited 11.

## 28-inherit-c-grouped

**Inheritance view: GROUPED LIST WITH SOURCE BADGES.**
Above the list: a thin horizontal proportion bar split by source (6 Periwinkle, 2 Cyan, 9 grey) with a legend "Shooter 6 · Games 2 · Default 9", and a segmented control All (active) / Set here / Inherited. Below, three cards side by side or stacked in two columns: "BUTTONS" (G1 to G11 in order), "DPI & REPORT RATE", "LIGHTING". Each row: setting name, effective value in mono, and at the right a small source badge ("Shooter", "Games", "Default") in the source colour. Rows set by Shooter have a Periwinkle left edge and brighter text, and a second small line under the value "replaces Games: DPI shift 800" (value struck through). Inherited rows are dimmer. Show one inherited row hovered, with an "Override here" button; Shooter rows have a "reset" icon button. DPI stages are drawn as five small mono pills with the default stage 2 marked by a dot.

## 28-inherit-d-chain-map

**Inheritance view: CHAIN BREADCRUMB + MOUSE MAP.**
At the top, a horizontal chain of three clickable cards joined by arrows: "Default · gives 9" → "Games · gives 2" → "Shooter · sets 6", each with its source colour on top; "Shooter" is the end of the chain. A hint "Click a profile to highlight what it gives". Below, split in two: left (about 60%) a flat line drawing of a computer mouse seen from above with leader lines to 11 small callouts G1 to G11, each callout showing the button's action and bordered in the colour of the profile it comes from (G6 and G9 Periwinkle and bold, all others grey). Right (about 40%) a compact list "DPI, RATE & LIGHTING": DPI stages, Default DPI, Report rate, Logo lighting, DPI indicator lighting, Lighting; each row with a coloured source dot and source name, and under overridden rows a struck-through "was ..." line with the replaced value. A popover is open on callout G6: "G6 · DPI shift 400 — set by Shooter", "Games: DPI shift 800" struck through, button "Reset to Games".
