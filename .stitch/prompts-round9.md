# Prompts, round 9: inheritance view, revised

User's decisions (2026-12-07): the grouped list (round 8 C) wins and the switching section stays; the matrix (round 8 B) comes back as a second mode behind a Grouped list / Matrix switcher; all columns resizable. `edit_screens` on the round 8 screens.

## 29-inherit-grouped

Edit of SCREEN-ID.

Edit this screen. Keep the title bar, sidebar, page header, profile tree, Name / Inherits from / Delete row, the three cards BUTTONS, DPI & REPORT RATE, LIGHTING with all their rows, and the bottom "Save to mouse" bar. Change only the following.
1. KEEP the full section "SWITCH TO THIS PROFILE WHEN" above the inheritance view (it replaces the one-line "Switches here for..." summary): a bordered list with two mono rows "D:\Games\ExampleShooter\ExampleShooter.exe" (select "in focus", small remove x) and "D:\Games\Arena\" (select "while running", small remove x); a link "+ Add app or folder"; four switches, all off: "Never switch to this profile automatically", "Pin this profile (turn off automatic switching)", "Use this profile's lighting everywhere", "Disable lighting in this profile". The detail panel scrolls vertically; render the whole scroll height (the screen may be taller than 760px).
2. PROFILE COLOURS (identity colours, used for dots, card outlines, column headers and values): Shooter = magenta #bb9af7; Games = orange #ff9e64; Default = teal #73daca. Periwinkle #7aa2f7 stays only for selection, focus and links. Recolour every row: its value, source name and left edge use the colour of the profile the value comes from.
3. At the top of the inheritance view add a segmented switcher "Grouped list" (active) | "Matrix", and keep the All / Set here / Inherited filter on the same row at the right.
4. REMOVE the horizontal proportion bar and its legend. In its place put three profile cards in one row, in exactly this left-to-right order: "Shooter · sets 6" , then "Games · gives 2", then "Default · gives 9". Each card has a coloured indicator dot and a 1px outline in its profile colour. Between the cards are arrows that point LEFT (from parent to child): Shooter <- Games <- Default.
5. Show the "Games" card clicked: it has a light orange fill, the rows that come from Games (Report rate, DPI indicator lighting) are highlighted with an orange tint, and all other rows are dimmed.
6. Show a small popover open above the "1000 Hz" value with an orange dot and the text "From Games".
7. Add a thin vertical drag handle between the BUTTONS column and the right-hand column, showing the columns are resizable.

## 29-inherit-matrix

Edit of SCREEN-ID.

Edit this screen. Keep the title bar, sidebar, page header, profile tree, Name / Inherits from / Delete row and the bottom "Save to mouse" bar. Change only the following.
1. KEEP the full section "SWITCH TO THIS PROFILE WHEN" above the inheritance view (it replaces the one-line "Switches here for..." summary): a bordered list with two mono rows "D:\Games\ExampleShooter\ExampleShooter.exe" (select "in focus", small remove x) and "D:\Games\Arena\" (select "while running", small remove x); a link "+ Add app or folder"; four switches, all off: "Never switch to this profile automatically", "Pin this profile (turn off automatic switching)", "Use this profile's lighting everywhere", "Disable lighting in this profile". The detail panel scrolls vertically; render the whole scroll height (the screen may be taller than 760px).
2. PROFILE COLOURS (identity colours, used for dots, card outlines, column headers and values): Shooter = magenta #bb9af7; Games = orange #ff9e64; Default = teal #73daca. Periwinkle #7aa2f7 stays only for selection, focus and links.
3. At the top of the inheritance view add a segmented switcher "Grouped list" | "Matrix" (active), and keep the All 17 / Set here 6 / Inherited 11 filter on the same row at the right.
4. Rebuild the table columns in exactly this left-to-right order: "Final" (leftmost, sticky; each cell shows the setting name and its effective value, the value coloured with the colour of the profile it comes from), then "Shooter", then "Games", then "Default". Remove the old "Setting" column. Each profile column header has a dot and a top border in its profile colour; small arrows between the headers point LEFT (parent to child). Profile columns show only what that profile itself sets; values replaced by a child are struck through and dimmed. Keep the reset / override actions at the right end of each Final cell.
5. Columns are wide, so the table overflows: show a visible horizontal scrollbar at the bottom of the table AND a vertical scrollbar at its right; the Default column is partly cut off at the right edge. The header row is sticky.
6. Show resize grips on every column header divider, with the divider between "Final" and "Shooter" hovered and highlighted.
7. Show a small popover open above the Final value of "Report rate" with an orange dot and the text "From Games".

## Hand patch to 29-inherit-matrix (not in Stitch)

Stitch's screen SCREEN-ID is out of date. Local HTML: table forced to 880px (so it scrolls sideways), column widths 300/170/150/170, 10px scrollbars, hover popover moved from Report rate to the G3 value ("From Default", beside it, cell highlighted). PNG re-rendered with headless Edge, 1280x1024 at 2x.

## Hand patch: profile colours (both screens)

Approved with: selected profile green, ancestors from a list of ten (DESIGN.md, "Profile identity colours"). Hex swap in the local HTML (Shooter #9ece6a, Games #bb9af7, Default #ff9e64), the tree's cyan "Games" label made plain, PNGs re-rendered with headless Edge.
