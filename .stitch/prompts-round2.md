# Prompts, round 2

## 04-dpi

A small native Windows desktop app that configures a Logitech G502 LIGHTSPEED gaming mouse: dense, quiet and utilitarian, like a code editor's settings window, in a deep midnight Tokyo Night theme. No account, no store, no news, no sign-in. This screen sets the mouse's DPI stages and report rate.

**Constraints:** show only the sections and controls listed below; no invented features beyond what is listed. No search bar, avatar, notifications, help menu, firmware update, charts or web-page chrome. Desktop window 1280 x 760.

**Colours (use exactly):** background Midnight Ink (#1a1b26); title bar and sidebar Deeper Night (#161720); borders and panels Storm Slate (#292e42); primary text Moonlit Lavender (#c0caf5); secondary text Faded Comet (#565f89); the only accent Periwinkle Signal (#7aa2f7); warning Amber Lantern (#e0af68); success Spring Leaf (#9ece6a). Inter for text, JetBrains Mono for every number.

**Page Structure:**
1. **Title bar (34px):** app name "tavo" on the left, minimise / maximise / close on the right. Nothing else.
2. **Sidebar (200px, left), same as the Buttons screen:**
   - Device block: "G502 LIGHTSPEED", battery icon with "78%" in Spring Leaf, "Connected" in Faded Comet.
   - Page list with icons: Buttons (mouse icon), DPI & Report rate (gauge icon, selected: periwinkle tint and left edge), Lighting (sun icon), Macros (keyboard icon).
   - "PROFILES" label, then an indented tree: Default > Desktop > Browser; Default > Games > Shooter (selected), Strategy. A ghost "+ New profile" button.
3. **Page header:** title "DPI & Report rate"; under it in Faded Comet "Shooter, inherits from Games". On the right a secondary "Save to mouse" button with a small amber chip icon. No other header controls.
4. **DPI stages group (main column, max about 640px wide, left-aligned):**
   - Section label "DPI STAGES" with a small tag "Set in Shooter" and a periwinkle dot.
   - One horizontal scale from 100 to 25,600 DPI (thin Storm Slate track, tick labels "100", "6,400", "12,800", "19,200", "25,600" in mono), with five small periwinkle markers on it at the stage values, numbered 1-5. Stage 2's marker is filled (default stage).
   - Under it a compact list of five rows, 32px each: stage number in mono, a number input with the value and unit "DPI", a radio "Default" (checked on stage 2), and a ghost delete icon button. Values: 800, 1600, 3200, 6400, 12000. Stage 3 has a small Spring Leaf tag "Active now".
   - A ghost "+ Add stage" button, disabled, with the hint "5 of 5 stages" in Faded Comet.
5. **DPI shift row:** label "DPI shift", value "400 DPI while G6 is held" in mono, and a ghost link "Change on Buttons".
6. **Report rate group:**
   - Section label "REPORT RATE" with a dim tag "Inherited from Games".
   - A segmented control "125 | 250 | 500 | 1000 Hz" with 1000 active, drawn muted because it is inherited, and a ghost link "Override in Shooter".
   - One hint line in Faded Comet: "Lower rates use less battery."
