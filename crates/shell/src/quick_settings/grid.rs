//! Where the tiles of the panel stand, and changing their set. Pure logic.

use config::{Tile, TileKind};

/// Columns of small tiles; a wide one takes two.
pub const COLUMNS: usize = 4;

/// The tiles row by row, in their order: one that does not fit in what is left
/// of a row starts the next.
pub fn rows(tiles: &[Tile]) -> Vec<Vec<Tile>> {
    let mut rows: Vec<Vec<Tile>> = Vec::new();
    let mut used = COLUMNS;
    for &tile in tiles {
        let span = span(tile);
        if used + span > COLUMNS {
            rows.push(Vec::new());
            used = 0;
        }
        if let Some(row) = rows.last_mut() {
            row.push(tile);
        }
        used += span;
    }
    rows
}

pub fn span(tile: Tile) -> usize {
    if tile.wide { 2 } else { 1 }
}

/// Columns of a row nothing stands in.
#[cfg(test)]
pub fn free(row: &[Tile]) -> usize {
    COLUMNS.saturating_sub(row.iter().map(|&tile| span(tile)).sum())
}

/// Puts the tile `kind` where `onto` stands; the ones between move over.
pub fn shift(tiles: &mut Vec<Tile>, kind: TileKind, onto: TileKind) {
    let place = |kind| tiles.iter().position(|tile| tile.kind == kind);
    if let (Some(from), Some(to)) = (place(kind), place(onto))
        && from != to
    {
        let tile = tiles.remove(from);
        tiles.insert(to, tile);
    }
}

pub fn add(tiles: &mut Vec<Tile>, kind: TileKind) {
    if tiles.iter().all(|tile| tile.kind != kind) {
        tiles.push(Tile { kind, wide: false });
    }
}

pub fn remove(tiles: &mut Vec<Tile>, kind: TileKind) {
    tiles.retain(|tile| tile.kind != kind);
}

pub fn resize(tiles: &mut [Tile], kind: TileKind) {
    for tile in tiles.iter_mut().filter(|tile| tile.kind == kind) {
        tile.wide = !tile.wide;
    }
}

/// The tiles that can still be added.
pub fn missing(tiles: &[Tile]) -> Vec<TileKind> {
    TileKind::ALL
        .into_iter()
        .filter(|kind| tiles.iter().all(|tile| tile.kind != *kind))
        .collect()
}

#[cfg(test)]
mod tests {
    use config::QuickConfig;

    use super::*;

    fn small(kind: TileKind) -> Tile {
        Tile { kind, wide: false }
    }

    fn wide(kind: TileKind) -> Tile {
        Tile { kind, wide: true }
    }

    fn kinds(tiles: &[Tile]) -> Vec<TileKind> {
        tiles.iter().map(|tile| tile.kind).collect()
    }

    #[test]
    fn the_default_set_fills_two_rows() {
        let rows = rows(&QuickConfig::default().tiles);
        assert_eq!(rows.iter().map(Vec::len).collect::<Vec<_>>(), [2, 4]);
        assert!(rows.iter().all(|row| free(row) == 0));
    }

    #[test]
    fn a_wide_tile_that_does_not_fit_starts_a_row() {
        let tiles = [
            small(TileKind::Theme),
            wide(TileKind::Wifi),
            wide(TileKind::Bluetooth),
        ];
        let rows = rows(&tiles);
        assert_eq!(rows.len(), 2);
        assert_eq!(free(&rows[0]), 1);
        assert_eq!(free(&rows[1]), 2);
        assert!(super::rows(&[]).is_empty());
    }

    #[test]
    fn a_tile_takes_the_place_of_the_one_it_is_dropped_on() {
        use TileKind::{Awake, Theme, Wifi};
        let start = vec![small(Wifi), small(Theme), small(Awake)];
        let mut tiles = start.clone();
        shift(&mut tiles, Wifi, Awake);
        assert_eq!(kinds(&tiles), [Theme, Awake, Wifi]);
        let mut tiles = start.clone();
        shift(&mut tiles, Awake, Wifi);
        assert_eq!(kinds(&tiles), [Awake, Wifi, Theme]);
        let mut tiles = start.clone();
        shift(&mut tiles, TileKind::Project, Wifi);
        assert_eq!(tiles, start);
    }

    #[test]
    fn tiles_come_once_go_and_change_size() {
        let mut tiles = Vec::new();
        add(&mut tiles, TileKind::Wifi);
        add(&mut tiles, TileKind::Wifi);
        assert_eq!(tiles, [small(TileKind::Wifi)]);
        resize(&mut tiles, TileKind::Wifi);
        assert!(tiles[0].wide);
        assert_eq!(missing(&tiles).len(), TileKind::ALL.len() - 1);
        remove(&mut tiles, TileKind::Wifi);
        assert_eq!(missing(&tiles), TileKind::ALL);
    }
}
