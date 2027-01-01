//! Screen position and size math, without Windows calls.

use super::theme;
use crate::config::Corner;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Pixels for a logical length. `dpi` is 96 at 100% scale.
pub fn scale(logical: i32, dpi: u32) -> i32 {
    (i64::from(logical) * i64::from(dpi) + 48).div_euclid(96) as i32
}

/// Top-left point of a window in the corner of `area`.
/// `stack` moves it away from the edge, beside another card.
pub fn corner_position(
    area: Area,
    size: (i32, i32),
    corner: Corner,
    margin: i32,
    stack: i32,
) -> (i32, i32) {
    let (w, h) = size;
    let x = match corner {
        Corner::TopLeft | Corner::BottomLeft => area.left + margin,
        Corner::TopRight | Corner::BottomRight => area.right - margin - w,
    };
    let y = match corner {
        Corner::TopLeft | Corner::TopRight => area.top + margin + stack,
        Corner::BottomLeft | Corner::BottomRight => area.bottom - margin - h - stack,
    };
    (x, y)
}

/// Logical height of a card with rows of these heights.
pub fn card_height(rows: &[i32]) -> i32 {
    let gaps = rows.len().saturating_sub(1) as i32;
    2 * theme::PADDING + rows.iter().sum::<i32>() + gaps * theme::ROW_GAP
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area { left: 100, top: 50, right: 1100, bottom: 850 };

    #[test]
    fn corners() {
        let size = (300, 200);
        assert_eq!(corner_position(AREA, size, Corner::TopLeft, 16, 0), (116, 66));
        assert_eq!(corner_position(AREA, size, Corner::TopRight, 16, 0), (784, 66));
        assert_eq!(corner_position(AREA, size, Corner::BottomLeft, 16, 0), (116, 634));
        assert_eq!(corner_position(AREA, size, Corner::BottomRight, 16, 0), (784, 634));
    }

    #[test]
    fn stack_moves_away_from_the_edge() {
        let size = (300, 100);
        assert_eq!(corner_position(AREA, size, Corner::TopRight, 16, 120), (784, 186));
        assert_eq!(corner_position(AREA, size, Corner::BottomRight, 16, 120), (784, 614));
    }

    #[test]
    fn scale_rounds() {
        assert_eq!(scale(320, 96), 320);
        assert_eq!(scale(320, 144), 480);
        assert_eq!(scale(5, 120), 6);
        assert_eq!(scale(0, 192), 0);
    }

    #[test]
    fn card_height_adds_rows_and_gaps() {
        assert_eq!(card_height(&[44]), 76);
        assert_eq!(card_height(&[32, 44, 24]), 32 + 100 + 2 * 16);
    }
}
