//! A two-panel split the user can drag.

use std::ops::Range;

use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::*;

/// `left` at `width` to begin with (the drag keeps it within `range`), a draggable divider, then
/// `right` taking the rest. The size lives with `id`, so it survives re-renders.
pub fn split(
    id: impl Into<ElementId>,
    width: Pixels,
    range: Range<Pixels>,
    left: impl IntoElement,
    right: impl IntoElement,
) -> impl IntoElement {
    h_resizable(id)
        .child(
            resizable_panel()
                .size(width)
                .size_range(range)
                .child(left.into_any_element()),
        )
        .child(resizable_panel().child(right.into_any_element()))
}
