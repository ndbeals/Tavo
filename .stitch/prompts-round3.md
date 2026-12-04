# Prompts, round 3

## 06-lighting

A small native Windows desktop app that configures a Logitech G502 LIGHTSPEED gaming mouse: dense, quiet and utilitarian, like a code editor's settings window, in a deep midnight Tokyo Night theme. No account, no store, no news, no sign-in. This screen sets the mouse's two lighting zones.

**Constraints:** show only the sections and controls listed below; no invented features beyond what is listed. No search bar, avatar, notifications, help menu, firmware update, music/game/screen sync, or web-page chrome. Desktop window 1280 x 760.

**Colours (use exactly):** background Midnight Ink (#1a1b26); title bar and sidebar Deeper Night (#161720); borders and panels Storm Slate (#292e42); primary text Moonlit Lavender (#c0caf5); secondary text Faded Comet (#565f89); the only accent Periwinkle Signal (#7aa2f7); warning Amber Lantern (#e0af68); success Spring Leaf (#9ece6a). Inter for text, JetBrains Mono for every number and hex code. Lighting colours the user picked are shown as true-colour swatches, the only saturated blocks on screen.

**Page Structure:**
1. **Title bar (34px):** app name "tavo" on the left, minimise / maximise / close on the right. Nothing else.
2. **Sidebar (200px, left), same as the other screens:** device block "G502 LIGHTSPEED" with battery "78%" in Spring Leaf and "Connected"; page list with icons: Buttons (mouse), DPI & Report rate (gauge), Lighting (sun, selected: periwinkle tint and left edge), Macros (keyboard icon); "PROFILES" tree: Default > Desktop > Browser; Default > Games > Shooter (selected), Strategy; ghost "+ New profile".
3. **Page header:** title "Lighting"; under it "Shooter, inherits from Games" in Faded Comet; on the right a secondary "Save to mouse" button with a small amber chip icon.
4. **Left half: mouse preview.** A flat line drawing of the mouse seen from above in thin slate-blue strokes (a simple placeholder is fine, it will be replaced), with its two lighting zones glowing softly in their current colours: the logo on the palm in coral (#ff6b6b) and the three small DPI indicator lights on the left edge in cyan (#2ac3de). Under it one hint line in Faded Comet: "Lighting off saves battery."
5. **Right half: two zone cards stacked, flat, hairline Storm Slate border, 6px corners:**
   - **Card "Logo"** with a small tag "Set in Shooter" and a periwinkle dot. A segmented control "Off | Fixed | Cycle | Breathing" with Breathing active. Rows (label left, control right): "Colour": a 20px coral swatch plus a mono hex input "#FF6B6B" and a row of 8 small preset swatches; "Period": number input "4000" with unit "ms"; "Brightness": slider at 80% with value "80 %" in mono.
   - **Card "DPI indicator"** with a dim tag "Inherited from Games". Segmented control with Cycle active, drawn muted because it is inherited, and a ghost link "Override in Shooter". Rows: "Period": "10000 ms"; "Brightness": "50 %". No colour row (cycle goes through all colours).
