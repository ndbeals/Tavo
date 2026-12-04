# Prompts, round 4

## 08-macros

A small native Windows desktop app that configures a Logitech G502 LIGHTSPEED gaming mouse: dense, quiet and utilitarian, like a code editor's settings window, in a deep midnight Tokyo Night theme. No account, no store, no news, no sign-in. This screen lists and edits macros.

**Constraints:** show only the sections and controls listed below; no invented features beyond what is listed. No search bar, avatar, notifications, help menu, firmware update, cloud sync, sharing or web-page chrome. Desktop window 1280 x 760.

**Colours (use exactly):** background Midnight Ink (#1a1b26); title bar and sidebar Deeper Night (#161720); borders and panels Storm Slate (#292e42); primary text Moonlit Lavender (#c0caf5); secondary text Faded Comet (#565f89); the only accent Periwinkle Signal (#7aa2f7); warning Amber Lantern (#e0af68); success Spring Leaf (#9ece6a); error Neon Rose (#f7768e). Inter for text, JetBrains Mono for key names, delays and every number.

**Page Structure:**
1. **Title bar (34px):** app name "tavo" on the left, minimise / maximise / close on the right. Nothing else.
2. **Sidebar (200px, left), same as the other screens:** device block "G502 LIGHTSPEED" with a battery icon and "78%" in Spring Leaf and "Connected"; page list with icons: Buttons (mouse), DPI & Report rate (gauge), Lighting (sun), Macros (keyboard icon, selected: periwinkle tint and left edge); "PROFILES" tree: Default > Desktop > Browser; Default > Games > Shooter (selected), Strategy; ghost "+ New profile".
3. **Page header:** title "Macros"; under it "Shared by all profiles" in Faded Comet; on the right a primary "+ New macro" button.
4. **Macro list (left column, 260px, hairline divider on its right):** 32px rows, each with the macro name and a small tag with its kind. Rows: "Reload burst" (Repeat while held, selected: periwinkle tint and left edge), "Craft stack" (Sequence), "Hold sprint" (Toggle), "Ping spam" (Repeat until stopped), "Signature" (Text). Under each name in Faded Comet mono: where it is used, e.g. "G9 in Shooter".
5. **Macro editor (rest of the width):**
   - Top row: name input "Reload burst"; a segmented control "No repeat | Repeat while held | Toggle | Repeat until stopped | Sequence | Text" with "Repeat while held" active.
   - A status line: Spring Leaf tag "Runs on the mouse" and Faded Comet text "Works without tavo running." (For "Repeat until stopped" the app would show an amber note "Needs a stop button"; not shown now.)
   - "Steps" list, compact 28px rows in a bordered table, mono text, each row: step number, an action with a small icon, and a ghost delete icon. Rows: 1 Key down R; 2 Delay 40 ms; 3 Key up R; 4 Delay 40 ms; 5 Mouse down Left; 6 Delay 20 ms; 7 Mouse up Left. The last row is followed by a dim mono line "repeats while the button is held".
   - Under the table: a secondary "Record" button with a small red dot, a ghost "+ Add step" menu button, and on the right a select "Delays: as recorded" (other choice: "Fixed 50 ms").
   - Footer row: "Used by" with a link-style mono chip "G9 in Shooter"; on the right a ghost danger "Delete macro" in Neon Rose.
