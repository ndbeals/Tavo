# Prompts, round 6

## 17-buttons-rail

Edit of screen 12-buttons (SCREEN-ID) with `edit_screens`, so the traced mouse drawing is kept.

Edit this screen (the approved Buttons page of tavo, a dense, quiet native Windows desktop app that configures a Logitech G502 LIGHTSPEED mouse, Tokyo Night theme). Keep everything that is already here exactly as it is, including the traced mouse drawings, callouts, leader lines, the G6 detail panel and the sidebar contents. Make only these changes, no invented features beyond what is listed (no search, avatar, notifications, help, firmware update or web chrome). Window stays 1280 x 760.

1. **Device rail (new, 40px wide, far left, between the window edge and the 200px sidebar, full height under the title bar):** background Deeper Night (#161720) with a hairline Storm Slate (#292e42) border on its right. Three square 28px icon buttons stacked from the top, 8px apart, Lucide outline icons in Faded Comet (#565f89): a mouse icon for "G502 LIGHTSPEED" (selected: Moonlit Lavender (#c0caf5) icon on Dusk Highlight (#2C3045) with a 2px Periwinkle Signal (#7aa2f7) left edge), a keyboard icon for "G915 TKL", a headphones icon for "PRO X Headset" (offline: icon at 40% opacity). No labels on the rail. The page area gets narrower by 40px; nothing else moves.
2. **Sidebar bottom:** a single gear icon button (Lucide settings, 16px, Faded Comet) pinned to the bottom-left of the sidebar with 16px padding. Nothing else is added to the sidebar.
3. **Title bar:** two small ghost icon buttons, undo (Lucide undo-2) and redo (Lucide redo-2), 16px icons in Faded Comet, placed just left of the minimise / maximise / close controls with 8px between them and 16px before minimise.
4. **Buttons page header:** a secondary button "Test buttons" (Storm Slate fill, 28px tall, 6px corners) placed left of the Base / G-Shift segmented control.
5. **Callouts:** after each callout's G-number add a small mono tag pill, 11px JetBrains Mono: "software" on G9 (the Macro "Reload burst" callout) in Amber Lantern (#e0af68) text on a 13% amber tint, and "native" on every other callout (G1, G2, G3, G4, G5, G6, G7, G8, G10, G11) in Faded Comet text on a Storm Slate tint. Keep callout text on one line; shrink leader lines rather than wrapping text.
