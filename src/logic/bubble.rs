//! Where the pet's speech bubble goes: centred above the pet, moved sideways
//! or under it to stay on screen, with its tail pointing at the pet.
//!
//! Shared by `mac/speech_bubble.rs` and `win/speech_bubble.rs`, which draw
//! it. Like `pet.rs`, positions are in points with y going UP.

use crate::logic::pet::{Area, PET_SIZE, Point};

/// Half the width of the tail's wide step. The tail stays this far plus
/// `TAIL_EDGE_GAP` from the bubble's corners.
pub const TAIL_HALF_WIDTH: f64 = 8.0;
/// The least space between the tail and the bubble's corners.
const TAIL_EDGE_GAP: f64 = 4.0;

/// Where the tail is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tail {
    /// Distance from the left of the bubble.
    pub x: f64,
    /// False when the bubble is under the pet, so the tail is on top.
    pub points_down: bool,
}

/// Where the bubble goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The bubble's bottom-left corner.
    pub origin: Point,
    pub tail: Tail,
}

/// Works out where a bubble of this size should go. `pet` is the pet's
/// bottom-left corner, and `area` the display it is on.
pub fn place(width: f64, height: f64, pet: Point, area: Area) -> Place {
    let pet_middle = pet.x + PET_SIZE / 2.0;

    // Centred on the pet, but moved sideways if that would leave the screen.
    let furthest_right = (area.x + area.width - width).max(area.x);
    // Everything is rounded to whole points, so the square edges of the
    // border and the stepped tail land on whole pixels and stay crisp. (The
    // pet itself moves in fractions of a point.)
    let x = (pet_middle - width / 2.0)
        .clamp(area.x, furthest_right)
        .round();

    // Above the pet, or below it if there is no room.
    let above = pet.y + PET_SIZE;
    let points_down = above + height <= area.y + area.height;
    let y = if points_down { above } else { pet.y - height }.round();

    // The tail still points at the pet, but stays clear of the corners.
    let margin = TAIL_HALF_WIDTH + TAIL_EDGE_GAP;
    let tail = Tail {
        x: (pet_middle - x)
            .clamp(margin, (width - margin).max(margin))
            .round(),
        points_down,
    };
    Place {
        origin: Point { x, y },
        tail,
    }
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 800.0,
    };
    const WIDTH: f64 = 200.0;
    const HEIGHT: f64 = 36.0;

    #[test]
    fn sits_centred_above_the_pet() {
        let place = place(WIDTH, HEIGHT, Point { x: 400.0, y: 300.0 }, SCREEN);
        assert_eq!(place.origin, Point { x: 348.0, y: 396.0 });
        assert_eq!(place.tail.x, 100.0);
        assert!(place.tail.points_down);
    }

    #[test]
    fn stays_on_screen_and_keeps_pointing_at_the_pet() {
        let left = place(WIDTH, HEIGHT, Point { x: 0.0, y: 300.0 }, SCREEN);
        assert_eq!(left.origin.x, 0.0);
        assert_eq!(left.tail.x, 48.0); // The middle of the pet.

        let right = place(WIDTH, HEIGHT, Point { x: 904.0, y: 300.0 }, SCREEN);
        assert_eq!(right.origin.x, 800.0);
        assert_eq!(right.tail.x, 152.0);
    }

    #[test]
    fn lands_on_whole_points_so_the_edges_stay_crisp() {
        // The pet is part-way between points, and the bubble is an odd width.
        let place = place(201.0, HEIGHT, Point { x: 31.3, y: 300.7 }, SCREEN);
        assert_eq!(place.origin.x.fract(), 0.0);
        assert_eq!(place.origin.y.fract(), 0.0);
        assert_eq!(place.tail.x.fract(), 0.0);
    }

    #[test]
    fn goes_under_the_pet_at_the_top_of_the_screen() {
        let place = place(WIDTH, HEIGHT, Point { x: 400.0, y: 704.0 }, SCREEN);
        assert_eq!(place.origin.y, 704.0 - 36.0);
        assert!(!place.tail.points_down);
    }
}
