//! The tiny drops of sweat that fly off the pet while it is being dragged,
//! as if it were struggling to get away.
//!
//! This only works out where the drops are. `mac/sweat_panel.rs` draws them,
//! and `mac/pet_controller.rs` says when the pet is being held.
//!
//! Like the rest of `logic/`, it never looks at the clock: `now` is passed in.

use std::time::Duration;

use fastrand::Rng;

use crate::logic::pet::{PET_SIZE, Point};

/// How far past the pet's square the drops may fly, on every side.
pub const SWEAT_REACH: f64 = 40.0;

// All distances are in points and all times in seconds, unless they say
// otherwise. Each pair is the smallest and largest; the real value is random.

/// Held for less than this, such as by a quick click, it doesn't sweat.
const FIRST_DROP_DELAY: Duration = Duration::from_millis(150);
const SECONDS_BETWEEN_DROPS: (f64, f64) = (0.07, 0.14);
/// How long each drop lasts. It fades out over the last part.
const LIFETIME: f64 = 0.6;
const FADE: f64 = 0.2;
/// Where a drop starts: this far left or right of the pet's middle, and this
/// high up, which is around the sides of its head.
const START_SIDEWAYS: (f64, f64) = (26.0, 38.0);
const START_HEIGHT: (f64, f64) = (60.0, 82.0);
/// Drops fly outwards and up, then gravity pulls them down.
const SPEED_SIDEWAYS: (f64, f64) = (35.0, 70.0);
const SPEED_UP: (f64, f64) = (50.0, 90.0);
const GRAVITY: f64 = 320.0;
/// The longest step handled at once, as for the pet.
const MAX_STEP: Duration = Duration::from_millis(100);

/// One drop in the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweatDrop {
    /// Measured from the pet's bottom-left corner, so drops move with it.
    pub position: Point,
    /// Some drops are a little smaller than others.
    pub small: bool,
    velocity: Point,
    /// Seconds since it appeared.
    age: f64,
}

impl SweatDrop {
    /// How solid to draw it: 1 is fully visible, 0 can't be seen.
    pub fn opacity(&self) -> f64 {
        ((LIFETIME - self.age) / FADE).clamp(0.0, 1.0)
    }
}

/// All the drops around the pet.
pub struct Sweat {
    drops: Vec<SweatDrop>,
    /// When to add the next drop. `None` while the pet isn't struggling.
    next_drop: Option<Duration>,
    /// Which side the next drop flies to. They take turns.
    to_the_right: bool,
    last_update: Duration,
    rng: Rng,
}

impl Sweat {
    pub fn new(rng: Rng) -> Self {
        Self {
            drops: Vec::new(),
            next_drop: None,
            to_the_right: false,
            last_update: Duration::ZERO,
            rng,
        }
    }

    /// The drops to draw now.
    pub fn drops(&self) -> &[SweatDrop] {
        &self.drops
    }

    /// Removes every drop at once, for when the pet is put away.
    pub fn clear(&mut self) {
        self.drops.clear();
    }

    /// Moves the drops along, and adds new ones while the pet is struggling.
    /// Once it stops, the drops already in the air finish falling.
    pub fn update(&mut self, struggling: bool, now: Duration) {
        let step = now.saturating_sub(self.last_update).min(MAX_STEP);
        let step = step.as_secs_f64();
        self.last_update = now;

        for drop in &mut self.drops {
            drop.velocity.y -= GRAVITY * step;
            drop.position.x += drop.velocity.x * step;
            drop.position.y += drop.velocity.y * step;
            drop.age += step;
        }
        self.drops.retain(|drop| drop.age < LIFETIME);

        if !struggling {
            self.next_drop = None;
            return;
        }
        // The delay counts from the first update of the struggle. Updates are
        // further apart than the delay while the pet rests, so the last one
        // before it was grabbed is no guide.
        let next_drop = *self.next_drop.get_or_insert(now + FIRST_DROP_DELAY);
        if now >= next_drop {
            self.add_drop();
            let wait = self.between(SECONDS_BETWEEN_DROPS);
            self.next_drop = Some(now + Duration::from_secs_f64(wait));
        }
    }

    fn add_drop(&mut self) {
        let side = if self.to_the_right { 1.0 } else { -1.0 };
        self.to_the_right = !self.to_the_right;
        let drop = SweatDrop {
            position: Point {
                x: PET_SIZE / 2.0 + side * self.between(START_SIDEWAYS),
                y: self.between(START_HEIGHT),
            },
            small: self.rng.bool(),
            velocity: Point {
                x: side * self.between(SPEED_SIDEWAYS),
                y: self.between(SPEED_UP),
            },
            age: 0.0,
        };
        self.drops.push(drop);
    }

    /// A random number between the two given.
    fn between(&mut self, (low, high): (f64, f64)) -> f64 {
        low + self.rng.f64() * (high - low)
    }
}

// Tests: run with `cargo test`. Not included in the finished app.
#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);

    /// Sweat with its own clock, so tests can say "struggle for 2 seconds".
    struct Test {
        sweat: Sweat,
        now: Duration,
    }

    impl Test {
        fn new() -> Self {
            let mut test = Self {
                sweat: Sweat::new(Rng::with_seed(1)),
                now: Duration::from_secs(100),
            };
            test.run(false, 0.1);
            test
        }

        fn run(&mut self, struggling: bool, seconds: f64) {
            for _ in 0..(seconds / FRAME.as_secs_f64()).ceil() as usize {
                self.now += FRAME;
                self.sweat.update(struggling, self.now);
            }
        }
    }

    #[test]
    fn only_sweats_while_struggling() {
        let mut test = Test::new();
        test.run(false, 5.0);
        assert!(test.sweat.drops().is_empty());
        // A quick click isn't a struggle.
        test.run(true, 0.1);
        test.run(false, 1.0);
        assert!(test.sweat.drops().is_empty());

        // Nor is one after a long gap, as when the pet was resting.
        test.now += Duration::from_millis(250);
        test.run(true, 0.1);
        test.run(false, 0.1);
        assert!(test.sweat.drops().is_empty());

        test.run(true, 0.4);
        assert!(!test.sweat.drops().is_empty());
        // Let go: the drops in the air finish falling, and no more appear.
        test.run(false, 0.05);
        assert!(!test.sweat.drops().is_empty());
        test.run(false, LIFETIME);
        assert!(test.sweat.drops().is_empty());
    }

    #[test]
    fn there_are_only_ever_a_few_drops_and_they_stay_close() {
        let mut test = Test::new();
        for _ in 0..5000 {
            test.run(true, 0.016);
            let drops = test.sweat.drops();
            assert!(drops.len() <= 9, "{} drops", drops.len());
            for drop in drops {
                // Leaves room for the drop's own size, so none are cut off.
                let allowed = -SWEAT_REACH + 4.0..=PET_SIZE + SWEAT_REACH - 8.0;
                assert!(allowed.contains(&drop.position.x), "{drop:?}");
                assert!(allowed.contains(&drop.position.y), "{drop:?}");
                assert!((0.0..=1.0).contains(&drop.opacity()));
            }
        }
    }

    #[test]
    fn drops_fly_off_both_sides_then_fall() {
        let mut test = Test::new();
        test.run(true, 0.5);
        let middle = PET_SIZE / 2.0;
        let drops = test.sweat.drops();
        assert!(drops.iter().any(|drop| drop.position.x < middle));
        assert!(drops.iter().any(|drop| drop.position.x > middle));

        let start = drops[0];
        test.run(false, 0.3);
        let later = test.sweat.drops()[0];
        assert!((later.position.x - middle).abs() > (start.position.x - middle).abs());
        assert!(later.velocity.y < start.velocity.y);
    }
}
