//! A grid with a pinned first column, columns to drag wider and scrollbars both ways (the kit's
//! data table).

use gpui_kit::component::Sizable as _;
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableEvent, TableState};
use gpui_kit::*;

use crate::assets::MONO_FONT;

/// The kit's small row height.
const ROW: f32 = 30.;
/// The most of the page a grid takes before it scrolls.
const MAX_HEIGHT: f32 = 380.;

/// What a [`Grid`] draws.
pub trait GridSource: 'static {
    /// A key and a title per column. The columns are only made again when these change.
    fn columns(&self) -> Vec<(String, String)>;
    /// A column's width before anyone drags it.
    fn width(&self, column: usize) -> Pixels;
    fn rows(&self) -> usize;
    fn head(&self, column: usize, cx: &mut App) -> AnyElement;
    fn cell(&self, row: usize, column: usize, cx: &mut App) -> AnyElement;
    /// The cell's accessible name.
    fn label(&self, row: usize, column: usize) -> Option<SharedString>;
}

/// A grid's state, kept by the view that shows it.
pub struct Grid<S: GridSource> {
    table: Entity<TableState<Delegate<S>>>,
    _resized: Subscription,
}

impl<S: GridSource> Grid<S> {
    pub fn new<V: 'static>(source: S, window: &mut Window, cx: &mut Context<V>) -> Self {
        let delegate = Delegate {
            source,
            widths: Vec::new(),
        };
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .col_movable(false)
                .sortable(false)
                .row_selectable(false)
                .col_selectable(false)
        });
        // A refresh asks for the widths again, so they have to be kept as dragged.
        let resized = cx.subscribe(&table, |_, table, event, cx| {
            if let TableEvent::ColumnWidthsChanged(widths) = event {
                let widths = widths.clone();
                table.update(cx, |table, _| table.delegate_mut().widths = widths);
            }
        });
        Grid {
            table,
            _resized: resized,
        }
    }

    pub fn set(&self, source: S, cx: &mut App) {
        self.table.update(cx, |table, cx| {
            let columns = table.delegate().source.columns() != source.columns();
            table.delegate_mut().source = source;
            if columns {
                table.refresh(cx);
            }
            cx.notify();
        });
    }

    /// As high as its rows, up to a limit.
    pub fn element(&self, cx: &App) -> Div {
        let rows = self.table.read(cx).delegate().source.rows() + 1;
        // Room for the scrollbar under the last row.
        let height = (rows as f32 * ROW + 14.).min(MAX_HEIGHT);
        div()
            .flex_none()
            .h(px(height))
            .font_family(MONO_FONT)
            .text_size(px(12.))
            .line_height(px(16.))
            .child(
                DataTable::new(&self.table)
                    .small()
                    .scrollbar_mode(ScrollbarMode::Always),
            )
    }
}

struct Delegate<S> {
    source: S,
    widths: Vec<Pixels>,
}

impl<S: GridSource> TableDelegate for Delegate<S> {
    fn columns_count(&self, _: &App) -> usize {
        self.source.columns().len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.source.rows()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let (key, title) = self.source.columns().swap_remove(col_ix);
        let dragged = self.widths.get(col_ix).copied();
        let column = Column::new(key, title)
            .width(dragged.unwrap_or_else(|| self.source.width(col_ix)))
            .min_width(px(90.))
            .movable(false)
            .selectable(false);
        match col_ix {
            0 => column.fixed_left(),
            _ => column,
        }
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.source.head(col_ix, cx)
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.source.cell(row_ix, col_ix, cx)
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, _: &App) -> Option<SharedString> {
        self.source.label(row_ix, col_ix)
    }
}
