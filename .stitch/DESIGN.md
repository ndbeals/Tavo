# Design System: tavo
**Project ID:** in `.stitch/metadata.json` (not tracked)

## 1. Visual Theme & Atmosphere

A **dense, quiet, utilitarian** native Windows desktop app for configuring a gaming mouse
(Logitech G502 LIGHTSPEED): DPI, report rate, lighting, button bindings, macros, profiles and
battery. It is the opposite of a flashy gaming-brand app: no account, no store, no news feed,
no splash art. It feels like a code editor's settings window, using the **Tokyo Night** palette:
deep ink-blue surfaces, soft lavender text and one calm periwinkle accent.

**Key characteristics:**
- Compact, editor-like density: small controls, tight rows, as much on screen as fits
- Flat surfaces separated by hairline borders, not shadows
- One accent colour, used sparingly for the primary action, focus and selection
- The one large element is a line drawing of the mouse with its buttons marked
- A native desktop window (custom title bar, sidebar), never a web page
- An opaque window (it must work on Windows 10): no translucency, blur or Mica

## 2. Color Palette & Roles

Colours come from the app's theme file. Each name in brackets is the theme key it maps to.

### Surfaces
- **Midnight Ink** (#1a1b26) [background]: page background, inputs, popovers.
- **Deeper Night** (#161720) [title_bar.background]: title bar and sidebar, so the frame recedes.
- **Storm Slate** (#292e42) [border, panel.background, secondary.background]: hairline borders,
  panels, secondary buttons.
- **Lifted Slate** (#2d3349) [secondary.hover.background]: hover on slate surfaces.
- **Dusk Highlight** (#2C3045) [accent.background]: selected sidebar row, active tab or segment.
- **Twilight Edge** (#3d4462) [window_border]: window outline and stronger borders.
- **Scroll Thumb** (#414868) [scrollbar.thumb.background].

### Text
- **Moonlit Lavender** (#c0caf5) [foreground]: primary text.
- **Faded Comet** (#565f89) [muted.foreground]: descriptions, units, section labels, metadata.

### Accent
- **Periwinkle Signal** (#7aa2f7) [primary.background, ring]: the only accent. Primary button fill
  with Midnight Ink text, focus rings, switches when on, the selected list row's left edge over a
  13% periwinkle tint (#7aa2f722, [list.active.background]).

### States
- **Spring Leaf** (#9ece6a) [base.green]: success, battery good, "connected".
- **Amber Lantern** (#e0af68) [base.yellow]: warnings, battery low, and actions that write to the
  mouse's flash memory ("Save to mouse").
- **Neon Rose** (#f7768e) [base.red]: errors, battery critical, destructive actions (Delete).
- **Glacier Cyan** (#7dcfff) [base.cyan]: hints and informational notes.

### Content colours
Lighting colours the user picks are shown as true-colour swatches, never tinted by the theme.
They are the only saturated colour blocks in the window.

### Profile identity colours (Profiles page, inheritance view)
Colour goes by position in the shown profile's chain. The shown (selected) profile is always Spring
Leaf green; its ancestors take these in order, parent first (after the tenth the list starts again):
1. #bb9af7
2. #ff9e64
3. #7dcfff
4. #1ba79f
5. #af8f15
6. #dd628e
7. #3c95f0
8. #feb8e6
9. #fdca3a
10. #0af2cd

Checked on #1a1b26 for contrast (3:1 or better) and for neighbouring pairs, colour-blind vision included.
A profile name is always shown with its colour (card, column header, row, hover popover).

The view (approved screens `designs/29-inherit-*`):
- A **Grouped list / Matrix** switcher, with All / Set here / Inherited beside it. The "Switch to this
  profile when" section stays above.
- **Grouped list:** one card per profile in the chain, selected profile leftmost, arrows pointing left
  (parent to child). Clicking a card highlights the settings that come from it and dims the rest.
- **Matrix:** columns Final (pinned: every setting, coloured by its source), selected profile, then
  ancestors. Scrolls both ways with scrollbars. Replaced values are struck through.
- Hovering a coloured value shows a popover naming its profile. All columns are resizable.

## 3. Typography Rules

- **UI font:** Inter (stands in for the system UI font).
  - Page titles: 600, 15px. Section labels: 600, 11px, uppercase, slight letter-spacing, Faded Comet.
  - Body and control text: 400, 13px, line-height 18px. Button text: 500, 13px.
- **Numeric font:** JetBrains Mono, 12-13px, for every value the mouse stores: DPI (1600),
  report rate (1000 Hz), macro delays (50 ms), battery (78%), key names in bindings. Numbers in
  columns line up.
- No display type: nothing larger than 15px except the DPI readout (20px, mono).

## 4. Component Stylings

* **Buttons:** 6px corners, compact (28px tall). Primary: Periwinkle Signal fill, Midnight Ink text.
  Secondary: Storm Slate fill. Ghost: text only, slate on hover. Danger ghost: Neon Rose text.
  "Save to mouse" is secondary with an Amber Lantern icon, since it writes to flash.
* **Inputs, selects, number inputs:** Midnight Ink fill, Storm Slate hairline, 6px corners, 28px
  tall, Periwinkle focus ring. Number inputs show the unit in Faded Comet after the value.
* **Sliders:** thin Storm Slate track, Periwinkle filled part and thumb, value in mono beside it.
* **Segmented controls and tabs:** Storm Slate track; the active segment on Dusk Highlight with
  Periwinkle text. Used for report rate (125 / 250 / 500 / 1000 Hz).
* **Switches, checkboxes, radios:** Periwinkle when on, Storm Slate when off.
* **Lists:** 28-32px rows; the selected row gets the periwinkle tint and left edge. DPI stages are
  a list: stage number, DPI value in mono, a dot marking the default stage, a tag on the shift stage.
* **Mouse diagram:** a flat line drawing of the mouse from above, strokes in Twilight Edge, buttons
  as numbered callouts with leader lines to their current binding. The selected button's callout is
  Periwinkle. Lighting zones show their colour as a soft fill on the drawing.
* **Colour swatches:** 20px squares, 4px corners, hairline Twilight Edge border, true colour inside.
* **Cards and groups:** 6px corners, transparent or Storm Slate fill, hairline border, flat.
  Dialogs and popovers: 8px corners, the only things with a soft shadow.
* **Tags:** small pills, tinted background in the state colour, text in that colour.
* **Icons:** Material Symbols Outlined (unfilled, weight 400), 14-16px, in Faded Comet or Moonlit Lavender. Lucide outline is a setting.
* **Device rail:** a 40px column left of the sidebar, Deeper Night with a Storm Slate hairline on its
  right. 28px square icon buttons, 8px apart, 16px icons in Faded Comet. Selected: Moonlit Lavender icon on
  Dusk Highlight with a 2px Periwinkle left edge. Offline devices seen this session stay, at 40% opacity.
* **Device dropdown:** in dropdown mode the device block is clickable (Dusk Highlight on hover; a chevron shows on
  hover and while open, none at rest) and opens a 260px popover: 44px
  rows with icon, name and a battery/state line; the current device on Dusk Highlight with a Periwinkle check.
* **Gear:** a 16px settings icon pinned to the bottom-left of the sidebar (16px padding); selected like a
  rail button. Settings has no row in the page list.
* **Settings view:** a 160px section list (28px rows, selected like the page list) beside one scrolling form
  column (max 680px). Form rows: 260px label column, 12px Faded Comet hint under the label, control on the right.
  Sections separated by hairlines. Start with Windows carries an Amber shield icon (UAC).
* **Title bar actions:** undo and redo as 16px ghost icon buttons just left of the window controls.
* **Dialogs:** the window dims under #00000080; dialog on Midnight Ink, Twilight Edge border, 8px corners,
  shadow 0 8px 24px rgba(0,0,0,0.45). Title 15px/600, body in Faded Comet, footer under a hairline:
  secondary actions (Browse…) on the left, Cancel (secondary) and the primary action on the right.
  Destructive confirms (Delete) use a solid Neon Rose button with Midnight Ink text.
* **Popovers and tooltips:** the dialog surface without the dim. Tooltips are one line of 12px mono
  (battery: voltage · time of reading · charge state).
* **Notices:** inside the window only, bottom-right of the page area, 16px from the edges, 380px wide,
  popover surface, a 16px icon in the state colour (Periwinkle info, Amber warning, Neon Rose error), a close x.
* **Banners:** a full-width row at the top of the affected area: Neon Rose at 8% (#f7768e14) with a 33%
  border (#f7768e55), message, mono file and line, and an action button (Open file). The area under it is
  dimmed to 50% and disabled.
* **State tags:** problems (Neon Rose on #f7768e22), out of date on mouse (Amber on #e0af6822); button
  callouts carry an 11px mono tag: native (Faded Comet on Storm Slate) or software (Amber on its 13% tint).
* **Empty and blocked states:** a centred 420-460px column in the page area: 28px icon in the state colour,
  15px/600 title, one or two Faded Comet lines, a mono error box when there is one, then the actions.
  The sidebar's picker and pages dim to 40% while blocked.

## 5. Layout Principles

- **Device rail:** with two or more devices (Settings → Device switcher: Automatic), a 40px rail sits left
  of the sidebar and the page area narrows by 40px; with one device the device block opens a dropdown instead.
- **Window:** 1280 x 760. A 34px custom title bar; a 200px sidebar on the left, the same on every page:
  device with battery and connection state; a compact profile picker (active profile and its parent; not shown
  on the Profiles page); then the page list: Buttons, DPI & Report rate, Lighting, Macros, Profiles. The
  profile tree lives only on the Profiles page. The page fills the rest.
- **Spacing:** 4px base. 8px between controls in a group, 16px page padding, 20px between groups.
- **Form rows:** label column on the left (about 140px), control on the right, rows 32px apart.
- **Split views:** columns divided by a single hairline, no coloured gutters.
- **Density over air:** prefer showing more to adding whitespace.

## 6. Design System Notes for Stitch Generation

### Language to Use
- **Atmosphere:** "dense, quiet desktop utility in a deep midnight theme"
- **Shapes:** "softly rounded corners (6px)"
- **Depth:** "flat surfaces separated by hairline borders"
- **Density:** "compact, editor-like controls"

### Avoid
- Gaming-brand styling: angular shapes, neon glows, RGB gradients, carbon-fibre textures, big
  product renders, splash art.
- Web-page patterns: top navigation bars, hero sections, link footers, avatars, sign-in,
  notification bells, account menus, search bars that search nothing.
- Firmware-update screens or buttons of any kind.
- Settings the mouse doesn't have: only what each prompt lists.
