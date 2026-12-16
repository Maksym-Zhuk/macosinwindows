//! Dock geometry in logical pixels. The dock is a row of cells along the edge it
//! stands at: icons, which take a slot, and lines, which are thin.

use config::{DockConfig, DockPosition};
use gpui::{Bounds, Pixels, point, px, size};

use super::Area;

/// Gap between the panel edge and the slots.
pub const PADDING: f32 = 6.0;
/// Room taken by a line, including its margins.
pub const SEPARATOR: f32 = 13.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Icon,
    Line,
}

#[derive(Debug, Clone)]
pub struct Layout {
    cells: Vec<Cell>,
    /// Icons more (or fewer) than `cells` that are on their way in or out.
    slack: f32,
    /// Room past the panel, away from its edge, for icons that grow.
    headroom: f32,
    pub position: DockPosition,
    pub slot: f32,
    pub margin: f32,
}

impl Layout {
    pub fn new(config: &DockConfig, cells: Vec<Cell>) -> Self {
        Self {
            cells,
            slack: 0.0,
            headroom: 0.0,
            position: config.position,
            slot: config.slot_size,
            margin: config.margin,
        }
    }

    /// The same with room for icons that are growing in or shrinking away:
    /// `slack` counts them in slots, negative for those not fully there yet.
    pub fn with_slack(mut self, slack: f32) -> Self {
        self.slack = slack;
        self
    }

    /// The same with a window taller by `headroom` than the panel.
    pub fn with_headroom(mut self, headroom: f32) -> Self {
        self.headroom = headroom;
        self
    }

    fn extent(&self, cell: Cell) -> f32 {
        match cell {
            Cell::Icon => self.slot,
            Cell::Line => SEPARATOR,
        }
    }

    /// How far the dock reaches along its edge.
    pub fn length(&self) -> f32 {
        PADDING * 2.0
            + self.cells.iter().map(|&c| self.extent(c)).sum::<f32>()
            + self.slot * self.slack
    }

    /// How thick the dock is, across its edge.
    pub fn thickness(&self) -> f32 {
        PADDING * 2.0 + self.slot
    }

    /// Whether the dock lies along the bottom.
    pub fn horizontal(&self) -> bool {
        self.position == DockPosition::Bottom
    }

    /// Width and height of the dock window.
    pub fn size(&self) -> (f32, f32) {
        let across = self.thickness() + self.headroom;
        if self.horizontal() {
            (self.length(), across)
        } else {
            (across, self.length())
        }
    }

    /// The strip the dock asks the system to keep free.
    pub fn reserved(&self) -> f32 {
        self.thickness() + self.margin * 2.0
    }

    /// Top-left corner of the dock on its edge, centred along it.
    pub fn origin(&self, area: Area) -> (f32, f32) {
        let (width, height) = self.size();
        match self.position {
            DockPosition::Bottom => (
                area.x + ((area.width - width) / 2.0).round(),
                area.bottom() - height - self.margin,
            ),
            DockPosition::Left => (
                area.x + self.margin,
                area.y + ((area.height - height) / 2.0).round(),
            ),
            DockPosition::Right => (
                area.right() - width - self.margin,
                area.y + ((area.height - height) / 2.0).round(),
            ),
        }
    }

    pub fn bounds(&self, area: Area) -> Bounds<Pixels> {
        let (x, y) = self.origin(area);
        let (width, height) = self.size();
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    /// Where the window stands when it has slid `by` (0 to 1) of the way out of
    /// the screen, from `origin`.
    pub fn slid(&self, origin: (f32, f32), area: Area, by: f32) -> (f32, f32) {
        let (width, _) = self.size();
        let (x, y) = origin;
        match self.position {
            DockPosition::Bottom => (x, y + (area.bottom() - y) * by),
            DockPosition::Left => (x + (area.x - width - x) * by, y),
            DockPosition::Right => (x + (area.right() - x) * by, y),
        }
    }

    /// Where a cell starts, relative to the dock, along its edge.
    fn start(&self, index: usize) -> f32 {
        PADDING
            + self
                .cells
                .iter()
                .take(index)
                .map(|&c| self.extent(c))
                .sum::<f32>()
    }

    /// Where a cell starts and how long it is, along the edge.
    pub fn span(&self, index: usize) -> (f32, f32) {
        let cell = self.cells.get(index).copied().unwrap_or(Cell::Icon);
        (self.start(index), self.extent(cell))
    }

    /// The middle of a cell along the edge, relative to the dock.
    pub fn center(&self, index: usize) -> f32 {
        let cell = self.cells.get(index).copied().unwrap_or(Cell::Icon);
        self.start(index) + self.extent(cell) / 2.0
    }

    /// The cell at `position` along the edge (relative to the dock); positions
    /// before the first cell count as the first, those after the last as the
    /// last.
    pub fn at(&self, position: f32) -> usize {
        let mut start = PADDING;
        for (index, &cell) in self.cells.iter().enumerate() {
            start += self.extent(cell);
            if position < start {
                return index;
            }
        }
        self.cells.len().saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout_at(position: DockPosition, icons: usize, lines: bool) -> Layout {
        // The launcher, the programs, a line and the bin, like the dock.
        let mut cells = vec![Cell::Icon; icons + 1];
        if lines {
            cells.push(Cell::Line);
            cells.push(Cell::Icon);
        }
        Layout {
            cells,
            slack: 0.0,
            headroom: 0.0,
            position,
            slot: 56.0,
            margin: 8.0,
        }
    }

    fn layout(apps: usize) -> Layout {
        layout_at(DockPosition::Bottom, apps, true)
    }

    fn area() -> Area {
        Area {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1032.0,
        }
    }

    #[test]
    fn headroom_makes_the_window_taller_away_from_the_edge() {
        let area = area();
        let plain = layout(3);
        let tall = layout(3).with_headroom(40.0);
        assert_eq!(tall.size().1, plain.size().1 + 40.0);
        // The panel stays where it was: the window grows upwards.
        assert_eq!(tall.origin(area).1, plain.origin(area).1 - 40.0);
        let right = layout_at(DockPosition::Right, 3, false).with_headroom(40.0);
        let (width, _) = right.size();
        assert_eq!(right.origin(area).0, 1920.0 - width - 8.0);
    }

    #[test]
    fn the_length_adds_up_icons_and_lines() {
        assert_eq!(layout(0).length(), 2.0 * PADDING + SEPARATOR + 2.0 * 56.0);
        assert_eq!(layout(5).length(), 2.0 * PADDING + SEPARATOR + 7.0 * 56.0);
    }

    #[test]
    fn without_lines_there_is_no_room_for_them() {
        let plain = layout_at(DockPosition::Bottom, 3, false);
        assert_eq!(plain.length(), 2.0 * PADDING + 4.0 * 56.0);
        assert_eq!(plain.center(3), PADDING + 56.0 * 3.5);
    }

    #[test]
    fn room_is_made_for_icons_on_their_way() {
        let base = layout(3).length();
        assert_eq!(layout(3).with_slack(0.5).length(), base + 28.0);
        assert_eq!(layout(3).with_slack(-1.0).length(), base - 56.0);
    }

    #[test]
    fn sits_centred_above_the_work_area_bottom() {
        let layout = layout(5);
        let (x, y) = layout.origin(area());
        assert_eq!(x, ((1920.0 - layout.length()) / 2.0).round());
        assert_eq!(y, 1032.0 - (56.0 + 2.0 * PADDING) - 8.0);
    }

    #[test]
    fn a_side_dock_is_a_column_centred_on_its_edge() {
        let left = layout_at(DockPosition::Left, 3, false);
        let (width, height) = left.size();
        assert_eq!(width, 56.0 + 2.0 * PADDING);
        assert_eq!(height, left.length());
        let (x, y) = left.origin(area());
        assert_eq!(x, 8.0);
        assert_eq!(y, ((1032.0 - height) / 2.0).round());
        let right = layout_at(DockPosition::Right, 3, false);
        assert_eq!(right.origin(area()).0, 1920.0 - width - 8.0);
    }

    #[test]
    fn pointer_position_maps_to_a_cell() {
        let layout = layout(3);
        assert_eq!(layout.at(-20.0), 0);
        assert_eq!(layout.at(layout.center(1)), 1);
        assert_eq!(layout.at(layout.center(3)), 3);
        // The line and the bin come after the programs.
        assert_eq!(layout.at(layout.center(4)), 4);
        assert_eq!(layout.at(layout.center(5)), 5);
        assert_eq!(layout.at(10_000.0), 5);
    }

    #[test]
    fn cells_are_placed_after_the_lines_before_them() {
        let layout = layout(2);
        assert_eq!(layout.center(0), PADDING + 28.0);
        assert_eq!(layout.center(2), PADDING + 28.0 + 112.0);
        // Cell 3 is the line, 4 the bin.
        assert_eq!(layout.center(3), PADDING + 168.0 + SEPARATOR / 2.0);
        assert_eq!(layout.center(4), PADDING + 168.0 + SEPARATOR + 28.0);
        assert_eq!(layout.center(4) + 28.0 + PADDING, layout.length());
    }

    #[test]
    fn sliding_goes_towards_the_edge_the_dock_stands_at() {
        let area = area();
        let bottom = layout_at(DockPosition::Bottom, 3, false);
        let origin = bottom.origin(area);
        assert_eq!(bottom.slid(origin, area, 0.0), origin);
        assert_eq!(bottom.slid(origin, area, 1.0).1, area.bottom());
        let left = layout_at(DockPosition::Left, 3, false);
        let slid = left.slid(left.origin(area), area, 1.0);
        assert_eq!(slid.0, area.x - left.size().0);
        let right = layout_at(DockPosition::Right, 3, false);
        assert_eq!(right.slid(right.origin(area), area, 1.0).0, area.right());
    }
}
