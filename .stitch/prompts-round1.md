# Prompts, round 1

## 01-buttons

A small native Windows desktop app that configures a Logitech G502 LIGHTSPEED gaming mouse: dense, quiet and utilitarian, like a code editor's settings window, in a deep midnight Tokyo Night theme. No account, no store, no news, no sign-in. This screen is the button editor.

**Constraints:** show only the sections and controls listed below; no invented features beyond what is listed. No search bar, avatar, notifications, help menu, firmware update or web-page chrome. Desktop window about 1100 x 720.

**Colours (use exactly):** background Midnight Ink (#1a1b26); title bar and sidebar Deeper Night (#161720); borders and panels Storm Slate (#292e42); primary text Moonlit Lavender (#c0caf5); secondary text Faded Comet (#565f89); the only accent Periwinkle Signal (#7aa2f7); warning Amber Lantern (#e0af68); success Spring Leaf (#9ece6a). Inter for text, JetBrains Mono for every number and key name.

**Page Structure:**
1. **Title bar (34px):** app name "tavo" on the left, minimise / maximise / close on the right. Nothing else.
2. **Sidebar (200px, left):**
   - Device block at the top: "G502 LIGHTSPEED", below it a small battery icon with "78%" in Spring Leaf and "Connected" in Faded Comet.
   - Page list: Buttons (selected: periwinkle tint and left edge), DPI & Report rate, Lighting, Macros.
   - "PROFILES" section label, then an indented tree showing inheritance: Default > Desktop > Browser; Default > Games > Shooter (selected), Strategy. A small ghost "+ New profile" button under the tree.
3. **Page header:** title "Buttons"; under it in Faded Comet "Shooter, inherits from Games". On the right a segmented control "Base | G-Shift" (Base active), and a secondary "Save to mouse" button with a small amber icon.
4. **Mouse diagram (main area, left two-thirds):** a flat line drawing of the mouse seen from above in thin slate-blue strokes, with a smaller side view next to it showing the thumb buttons. Eleven numbered callouts with thin leader lines to labels, arranged in columns on both sides of the drawing. Each label: button name in mono, then its action:
   G1 Left click, G2 Right click, G3 Middle click, G4 Back, G5 Forward, G6 DPI shift (400), G7 DPI down, G8 DPI up, G9 Macro "Reload burst", G10 Scroll left, G11 Scroll right.
   Actions set in this profile (G6, G9) are in Moonlit Lavender with a small periwinkle dot; inherited ones are in Faded Comet. G6 is selected: its callout and label are Periwinkle.
5. **Button panel (right, about 320px, divided by a hairline):** header "G6, sniper button". A compact form with labels on the left:
   - Action: select showing "DPI shift" (other choices: Mouse button, Key, Macro, DPI, Profile, G-Shift, Disabled).
   - DPI while held: number input "400" with unit "DPI".
   - A small row: tag "Set in Shooter" and a ghost link "Reset to inherited (Games: DPI shift 800)".
