# Prompts, round 5

## 10-profiles

A small native Windows desktop app that configures a Logitech G502 LIGHTSPEED gaming mouse: dense, quiet and utilitarian, like a code editor's settings window, in a deep midnight Tokyo Night theme. No account, no store, no news, no sign-in. This screen manages profiles: a tree where each profile inherits from one parent and stores only what it changes, plus the rules that switch profiles automatically.

**Constraints:** show only the sections and controls listed below; no invented features beyond what is listed. No avatar, notifications, help menu, firmware update, cloud sync, sharing or web-page chrome. Desktop window 1280 x 760.

**Colours (use exactly):** background Midnight Ink (#1a1b26); title bar and sidebar Deeper Night (#161720); borders and panels Storm Slate (#292e42); primary text Moonlit Lavender (#c0caf5); secondary text Faded Comet (#565f89); the only accent Periwinkle Signal (#7aa2f7); warning Amber Lantern (#e0af68); success Spring Leaf (#9ece6a); error Neon Rose (#f7768e). Inter for text, JetBrains Mono for paths, numbers and setting values.

**Page Structure:**
1. **Title bar (34px):** app name "tavo" on the left, minimise / maximise / close on the right. Nothing else.
2. **Sidebar (200px, left), same as the other screens:** device block "G502 LIGHTSPEED" with battery icon, "78%" in Spring Leaf, "Connected"; page list with icons: Buttons (mouse), DPI & Report rate (gauge), Lighting (sun), Macros (keyboard icon), Profiles (layers icon, selected: periwinkle tint and left edge). No profile tree in the sidebar on this screen.
3. **Page header:** title "Profiles"; under it in Faded Comet "Active now: Shooter (ExampleShooter.exe in focus)" with a small Spring Leaf dot; on the right a secondary "Scan for games" button and a primary "+ New profile" button.
4. **Profile tree (left column, 280px, hairline divider on its right):** a small search input "Search profiles or apps" at the top; then the tree with indent guides, 28px rows: Default (root, small "fallback" tag) > Desktop > Browser; Default > Games > Shooter (selected: periwinkle tint and left edge, small Spring Leaf "active" dot), Strategy, Racing. Each row shows on the right, in Faded Comet mono, how many settings it changes, e.g. "6 set". At the bottom of the column a mono line "G-Shift layers are shown inside each profile".
5. **Profile detail (rest of the width), for "Shooter":**
   - Top row: name input "Shooter"; "Inherits from" select showing "Games"; a ghost danger "Delete" at the far right in Neon Rose.
   - **"SWITCH TO THIS PROFILE WHEN"** section label. A compact table of app links, 30px rows, mono paths: "D:\Games\ExampleShooter\ExampleShooter.exe" with a small select "in focus"; "D:\Games\Arena\" (a folder) with select "while running"; a ghost "+ Add app or folder" button. Below the table two switches with labels: "Never switch to this profile automatically" (off) and "Pin this profile (turn off automatic switching)" (off).
   - **"WHAT SHOOTER CHANGES"** section label with a tag "6 of 41 settings". A dense two-column list of the settings this profile sets, each row: setting name, value in mono, and a ghost "reset" link: "G6 · DPI shift 400"; "G9 · Macro Reload burst"; "DPI stages · 800 / 1600 / 3200 / 6400 / 12000"; "Default DPI · stage 2"; "Logo lighting · Breathing #FF6B6B"; "Lighting lock · off". A checkbox "Show inherited settings too" (off), with a hint in Faded Comet: "Inherited settings appear dimmed with the profile they come from."
   - **"ON THE MOUSE"** section label: a mono line "Onboard slot 1 · saved 3 days ago" and a secondary "Save to mouse" button with a small amber chip icon and the hint "Writes to the mouse's flash memory".
