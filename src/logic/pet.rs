//! The pet's behaviour: where it is, what it is doing and what it is saying.
//!
//! This only works out numbers and words. `mac/` draws the result, and tells
//! the pet when it is picked up or when a distracting app appears.
//!
//! The pet is always doing one of five things (see `Activity`):
//!
//!   Idle <-> Walking            normal life, switching at random times
//!   WindingUp -> Chasing        a distracting app appeared
//!   Held                        the user is dragging it
//!
//! Like the timer, it never looks at the clock. `now` is passed in, so tests
//! can run through minutes of behaviour instantly.
//!
//! Positions are in points, macOS's unit of length. As on macOS, y goes UP,
//! and the pet's position is the bottom-left corner of its square.

use std::f64::consts::{PI, TAU};
use std::time::Duration;

use fastrand::Rng;

use crate::logic::lines::{self, Mood};

/// The pet's width and height.
pub const PET_SIZE: f64 = 96.0;

// ----- Movement. Speeds are in points per second. -----
const WALK_SPEED: f64 = 90.0;
const CHASE_SPEED: f64 = 150.0;
/// How long one hop takes while moving, in seconds.
const HOP_SECONDS: f64 = 0.26;
const HOP_HEIGHT: f64 = 5.0;
/// The furthest the pet jitters in each direction while shaking.
const SHAKE_DISTANCE: f64 = 2.0;
const SHAKE_INTERVAL: Duration = Duration::from_millis(70);

// ----- Timing -----
/// Shortest and longest idle, in seconds. The real time is random.
const IDLE_SECONDS: (f64, f64) = (4.0, 9.0);
const WALK_SECONDS: (f64, f64) = (3.0, 7.0);
/// How long it shakes on the spot before a chase, as a warning.
const WIND_UP: Duration = Duration::from_millis(800);
/// The longest step handled in one update. Without this, the pet would jump
/// across the screen when the Mac wakes from sleep.
const MAX_STEP: Duration = Duration::from_millis(100);

// ----- Speech -----
const TALK_EVERY_N_IDLES: u32 = 3;
const IDLE_LINE_TIME: Duration = Duration::from_secs(3);
/// How long it must be held before complaining.
const HELD_LINE_DELAY: Duration = Duration::from_millis(600);

/// A place on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// The part of the screen the pet may be in. `x` and `y` are its bottom-left
/// corner, and can be negative when there are several displays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    /// The furthest right and up the pet can be and still fit inside.
    fn top_right(&self) -> Point {
        Point {
            x: self.x + (self.width - PET_SIZE).max(0.0),
            y: self.y + (self.height - PET_SIZE).max(0.0),
        }
    }

    /// Moves a position to the nearest one where the whole pet fits.
    fn keep_inside(&self, position: Point) -> Point {
        let max = self.top_right();
        Point {
            x: position.x.clamp(self.x, max.x),
            y: position.y.clamp(self.y, max.y),
        }
    }
}

/// Which way the pet faces. Settings also use this to store which way the
/// user's own picture faces, written "left" or "right" in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    Left,
    Right,
}

/// Where a chase is heading.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    position: Point,
    /// The display it is on, where the pet will live afterwards.
    area: Area,
}

/// What the pet is doing, with only the details that activity needs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Activity {
    Idle {
        until: Duration,
    },
    Walking {
        since: Duration,
        until: Duration,
        /// Points per second in each direction.
        velocity: Point,
    },
    /// Shaking on the spot before a chase.
    WindingUp {
        until: Duration,
        target: Target,
    },
    Chasing {
        since: Duration,
        target: Target,
    },
    Held {
        since: Duration,
        /// Where to run once put down, if there is something to chase.
        chase_after: Option<Target>,
    },
}

/// Words in the speech bubble.
#[derive(Clone, Copy, Debug)]
struct Speech {
    text: &'static str,
    /// When to stop. `None` means something else will end it.
    until: Option<Duration>,
}

/// How to draw the pet right now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Where to draw it, including any hop or shake.
    pub position: Point,
    /// The same without the hop or shake. The speech bubble uses this, so the
    /// words stay steady and easy to read.
    pub resting: Point,
    pub facing: Facing,
    /// What the speech bubble says, if there is one.
    pub speech: Option<&'static str>,
}

/// The pet itself.
pub struct Pet {
    area: Area,
    /// Where it really is, without hops or shakes.
    position: Point,
    facing: Facing,
    activity: Activity,
    mood: Mood,
    speech: Option<Speech>,
    /// The last idle line, so it isn't said twice in a row.
    last_line: Option<&'static str>,
    idle_count: u32,
    shake: Point,
    next_shake: Duration,
    last_update: Duration,
    rng: Rng,
}

impl Pet {
    /// Creates a pet somewhere random in `area`. Use `Rng::new()` in the app;
    /// tests use a fixed seed so they behave the same every time.
    pub fn new(area: Area, now: Duration, mut rng: Rng) -> Self {
        let max = area.top_right();
        let position = Point {
            x: between(&mut rng, (area.x, max.x)),
            y: between(&mut rng, (area.y, max.y)),
        };
        let mut pet = Self {
            area,
            position,
            facing: Facing::Left,
            activity: Activity::Idle { until: now }, // Set properly below.
            mood: Mood::Waiting,
            speech: None,
            last_line: None,
            idle_count: 0,
            shake: Point { x: 0.0, y: 0.0 },
            next_shake: now,
            last_update: now,
            rng,
        };
        pet.become_idle(now);
        pet
    }

    // ----- Reading the pet -----

    /// How to draw the pet at this moment.
    pub fn pose(&self, now: Duration) -> Pose {
        let mut position = self.position;
        match self.activity {
            Activity::Idle { .. } => {}
            Activity::Walking { since, .. } | Activity::Chasing { since, .. } => {
                position.y += hop_height(now.saturating_sub(since));
            }
            Activity::WindingUp { .. } | Activity::Held { .. } => {
                position.x += self.shake.x;
                position.y += self.shake.y;
            }
        }
        Pose {
            position,
            resting: self.position,
            facing: self.facing,
            speech: self.speech.map(|speech| speech.text),
        }
    }

    /// Whether the pet is moving. When it isn't, the app can update it less
    /// often to save power.
    pub fn is_moving(&self) -> bool {
        !matches!(self.activity, Activity::Idle { .. })
    }

    /// Whether the user is holding it with the mouse.
    pub fn is_held(&self) -> bool {
        matches!(self.activity, Activity::Held { .. })
    }

    // ----- Things that happen to the pet -----

    /// Tells the pet what the user is doing, so its idle lines make sense.
    pub fn set_mood(&mut self, mood: Mood) {
        self.mood = mood;
    }

    /// Changes where the pet may go.
    ///
    /// Call this when the user drags the pet onto another display, or when
    /// the display's size changes. In the second case, cancel any chase too,
    /// as its destination may no longer exist.
    pub fn set_area(&mut self, area: Area) {
        self.area = area;
        // A pet on an errand may still be crossing over from another display,
        // and one being held follows the mouse.
        if matches!(
            self.activity,
            Activity::Idle { .. } | Activity::Walking { .. }
        ) {
            self.position = area.keep_inside(self.position);
        }
    }

    /// Puts the pet at `position`, on a display now described by `area`.
    ///
    /// For when the numbers for the same place on screen change. On Windows,
    /// points depend on the display's scale (see `win/screens.rs`), so when
    /// the user changes it, or the pet ends up on a display with another
    /// one, its position must be given again in the new display's points.
    /// Whatever it was doing carries on from there.
    // macOS measures in points that don't change with the display, so only
    // Windows needs this.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn relocate(&mut self, position: Point, area: Area) {
        self.area = area;
        self.position = area.keep_inside(position);
    }

    /// Says something for a while, replacing whatever it was saying.
    pub fn say(&mut self, text: &'static str, time: Duration, now: Duration) {
        self.speech = Some(Speech {
            text,
            until: Some(now + time),
        });
    }

    /// Sends the pet charging so that its middle ends up at `target`, or as
    /// close as it can get while staying on the screen.
    ///
    /// `area` is the display the target is on. `update` returns true when the
    /// pet gets there. If it is already chasing, this only changes where it
    /// is going, so it is safe to call again when the target moves. If it is
    /// being held, it runs as soon as it is put down, without a warning.
    pub fn chase(&mut self, target: Point, area: Area, now: Duration) {
        let target = Target {
            position: area.keep_inside(Point {
                x: target.x - PET_SIZE / 2.0,
                y: target.y - PET_SIZE / 2.0,
            }),
            area,
        };
        match &mut self.activity {
            Activity::Idle { .. } | Activity::Walking { .. } => {
                self.activity = Activity::WindingUp {
                    until: now + WIND_UP,
                    target,
                };
                self.say(lines::CHASE, WIND_UP, now);
            }
            Activity::WindingUp { target: old, .. } | Activity::Chasing { target: old, .. } => {
                let previous = std::mem::replace(old, target);
                self.settle_on_nearest_display(previous);
            }
            Activity::Held { chase_after, .. } => *chase_after = Some(target),
        }
    }

    /// Calls off a chase, for example because the user left the app in time.
    /// Does nothing if there isn't one.
    pub fn cancel_chase(&mut self, now: Duration) {
        match &mut self.activity {
            Activity::WindingUp { target, .. } | Activity::Chasing { target, .. } => {
                let target = *target;
                self.stop_saying(lines::CHASE);
                self.settle_on_nearest_display(target);
                self.become_idle(now);
            }
            Activity::Held { chase_after, .. } => *chase_after = None,
            Activity::Idle { .. } | Activity::Walking { .. } => {}
        }
    }

    /// The user grabbed the pet. A chase carries on when it is put down.
    pub fn pick_up(&mut self, now: Duration) {
        let chase_after = match self.activity {
            Activity::WindingUp { target, .. } | Activity::Chasing { target, .. } => {
                self.settle_on_nearest_display(target);
                Some(target)
            }
            Activity::Held { .. } => return,
            Activity::Idle { .. } | Activity::Walking { .. } => None,
        };
        self.activity = Activity::Held {
            since: now,
            chase_after,
        };
        self.stop_saying(lines::CHASE);
    }

    /// Moves the pet with the mouse. Does nothing unless it is being held.
    ///
    /// `position` is for the pet's bottom-left corner, not the mouse: take the
    /// mouse position and subtract where on the pet it was grabbed.
    pub fn drag_to(&mut self, position: Point) {
        if matches!(self.activity, Activity::Held { .. }) {
            self.position = self.area.keep_inside(position);
        }
    }

    /// The user let go of the pet.
    pub fn put_down(&mut self, now: Duration) {
        if let Activity::Held { chase_after, .. } = self.activity {
            self.stop_saying(lines::HELD);
            match chase_after {
                Some(target) => self.activity = Activity::Chasing { since: now, target },
                None => self.become_idle(now),
            }
        }
    }

    // ----- Time passing -----

    /// Moves the pet along. Call this many times a second while it is moving.
    ///
    /// Returns true at the moment it reaches what it was chasing.
    pub fn update(&mut self, now: Duration) -> bool {
        let step = now.saturating_sub(self.last_update).min(MAX_STEP);
        self.last_update = now;

        if let Some(Speech {
            until: Some(until), ..
        }) = self.speech
            && now >= until
        {
            self.speech = None;
        }

        match self.activity {
            Activity::Idle { until } => {
                if now >= until {
                    self.start_walking(now);
                }
            }
            Activity::Walking { until, .. } => {
                if now >= until {
                    self.become_idle(now);
                } else {
                    self.walk(step);
                }
            }
            Activity::WindingUp { until, target } => {
                self.update_shake(now);
                if now >= until {
                    self.activity = Activity::Chasing { since: now, target };
                }
            }
            Activity::Chasing { target, .. } => {
                if self.run_towards(target.position, step) {
                    self.area = target.area;
                    self.become_idle(now);
                    return true;
                }
            }
            Activity::Held { since, .. } => {
                self.update_shake(now);
                if self.speech.is_none() && now >= since + HELD_LINE_DELAY {
                    self.speech = Some(Speech {
                        text: lines::HELD,
                        until: None, // Keeps complaining until put down.
                    });
                }
            }
        }
        false
    }

    // ----- Steps used above -----

    /// Stops for a random time. Every few stops, it also says something.
    fn become_idle(&mut self, now: Duration) {
        let until = now + random_time(&mut self.rng, IDLE_SECONDS);
        self.activity = Activity::Idle { until };
        // The display may have changed while it was held or running.
        self.position = self.area.keep_inside(self.position);

        self.idle_count += 1;
        // Don't talk over something more important, like an announcement.
        if self.idle_count.is_multiple_of(TALK_EVERY_N_IDLES) && self.speech.is_none() {
            let line = lines::idle(self.mood, self.last_line, &mut self.rng);
            self.last_line = Some(line);
            self.say(line, IDLE_LINE_TIME, now);
        }
    }

    /// Ends a speech early, but only if it is the one given. This way, an
    /// announcement isn't cut short by something unrelated.
    fn stop_saying(&mut self, text: &str) {
        if self.speech.is_some_and(|speech| speech.text == text) {
            self.speech = None;
        }
    }

    /// Used when a chase is interrupted or redirected. The pet may be on its old display,
    /// on the target's, or in between, so it stays on whichever is closest.
    fn settle_on_nearest_display(&mut self, target: Target) {
        let distance_to = |area: Area| {
            let inside = area.keep_inside(self.position);
            (inside.x - self.position.x).hypot(inside.y - self.position.y)
        };
        if distance_to(target.area) < distance_to(self.area) {
            self.area = target.area;
        }
    }

    /// Sets off in a random direction for a random time.
    fn start_walking(&mut self, now: Duration) {
        let angle = self.rng.f64() * TAU; // TAU radians is a full circle.
        self.activity = Activity::Walking {
            since: now,
            until: now + random_time(&mut self.rng, WALK_SECONDS),
            velocity: Point {
                x: angle.cos() * WALK_SPEED,
                y: angle.sin() * WALK_SPEED,
            },
        };
    }

    /// Takes one step, turning around at the edges of the area.
    fn walk(&mut self, step: Duration) {
        let Activity::Walking { velocity, .. } = &mut self.activity else {
            return;
        };
        let seconds = step.as_secs_f64();
        let next = Point {
            x: self.position.x + velocity.x * seconds,
            y: self.position.y + velocity.y * seconds,
        };
        self.position = self.area.keep_inside(next);
        // If it had to be moved back inside, it hit an edge: go the other way.
        if self.position.x != next.x {
            velocity.x = -velocity.x;
        }
        if self.position.y != next.y {
            velocity.y = -velocity.y;
        }
        self.facing = facing(velocity.x, self.facing);
    }

    /// Takes one fast step straight towards `target`. Returns true on arrival.
    fn run_towards(&mut self, target: Point, step: Duration) -> bool {
        let dx = target.x - self.position.x;
        let dy = target.y - self.position.y;
        let distance = dx.hypot(dy);
        let stride = CHASE_SPEED * step.as_secs_f64();
        self.facing = facing(dx, self.facing);

        if distance <= stride {
            self.position = target;
            return true;
        }
        self.position.x += dx / distance * stride;
        self.position.y += dy / distance * stride;
        false
    }

    /// Picks a new random jitter every `SHAKE_INTERVAL`.
    fn update_shake(&mut self, now: Duration) {
        if now >= self.next_shake {
            let range = (-SHAKE_DISTANCE, SHAKE_DISTANCE);
            self.shake = Point {
                x: between(&mut self.rng, range),
                y: between(&mut self.rng, range),
            };
            self.next_shake = now + SHAKE_INTERVAL;
        }
    }
}

// ----- Small helpers -----

/// Which way to face when moving sideways by `dx`. Keeps the current way when
/// moving straight up or down.
fn facing(dx: f64, current: Facing) -> Facing {
    if dx > 0.0 {
        Facing::Right
    } else if dx < 0.0 {
        Facing::Left
    } else {
        current
    }
}

/// How high the pet is off the ground, given how long it has been moving.
/// The shape is a row of bumps: up, down, up, down.
fn hop_height(moving_for: Duration) -> f64 {
    (moving_for.as_secs_f64() / HOP_SECONDS * PI).sin().abs() * HOP_HEIGHT
}

/// A random number between the two given.
fn between(rng: &mut Rng, (low, high): (f64, f64)) -> f64 {
    low + rng.f64() * (high - low)
}

/// A random length of time, given the shortest and longest in seconds.
fn random_time(rng: &mut Rng, seconds: (f64, f64)) -> Duration {
    Duration::from_secs_f64(between(rng, seconds))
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
    /// A second display, to the left of the first.
    const LEFT_SCREEN: Area = Area {
        x: -1000.0,
        ..SCREEN
    };
    const FRAME: Duration = Duration::from_millis(16);

    /// A pet with its own clock, so tests can say "run for 5 seconds".
    struct Test {
        pet: Pet,
        now: Duration,
    }

    impl Test {
        fn new(seed: u64) -> Self {
            let now = Duration::from_secs(100);
            Self {
                pet: Pet::new(SCREEN, now, Rng::with_seed(seed)),
                now,
            }
        }

        /// Updates once. Returns true if the pet reached its target.
        fn frame(&mut self) -> bool {
            self.now += FRAME;
            self.pet.update(self.now)
        }

        /// Runs for a while. Returns how many times it reached a target.
        fn run(&mut self, seconds: f64) -> usize {
            let frames = (seconds / FRAME.as_secs_f64()).ceil() as usize;
            (0..frames).filter(|_| self.frame()).count()
        }

        /// Runs until the pet starts walking.
        fn run_until_walking(&mut self) {
            while !matches!(self.pet.activity, Activity::Walking { .. }) {
                self.frame();
            }
        }

        fn speech(&self) -> Option<&'static str> {
            self.pet.pose(self.now).speech
        }
    }

    fn is_inside(position: Point, area: Area) -> bool {
        area.keep_inside(position) == position
    }

    fn distance(a: Point, b: Point) -> f64 {
        (a.x - b.x).hypot(a.y - b.y)
    }

    #[test]
    fn alternates_between_idling_and_walking_for_the_right_times() {
        let mut test = Test::new(1);
        for _ in 0..20 {
            assert!(!test.pet.is_moving());
            let start = test.now;
            test.run_until_walking();
            let idle = (test.now - start).as_secs_f64();
            assert!((4.0..9.1).contains(&idle), "idled for {idle} s");

            assert!(test.pet.is_moving());
            let start = test.now;
            while test.pet.is_moving() {
                test.frame();
            }
            let walk = (test.now - start).as_secs_f64();
            assert!((3.0..7.1).contains(&walk), "walked for {walk} s");
        }
    }

    #[test]
    fn walks_at_the_right_speed() {
        let mut test = Test::new(2);
        // Plenty of room, so it can't reach an edge.
        test.pet.area = Area {
            x: -5000.0,
            y: -5000.0,
            width: 10_000.0,
            height: 10_000.0,
        };
        test.run_until_walking();
        let start = test.pet.position;
        test.run(1.0);
        let walked = distance(start, test.pet.position);
        // Within a couple of frames of one second's walk.
        assert!(
            (walked - WALK_SPEED).abs() < WALK_SPEED * 0.04,
            "walked {walked} points"
        );
    }

    #[test]
    fn stays_on_screen_and_faces_the_way_it_walks() {
        // A small area, so it bounces off the edges often.
        let small = Area {
            x: -300.0,
            y: 50.0,
            width: 200.0,
            height: 180.0,
        };
        let mut test = Test::new(3);
        test.pet.set_area(small);
        let mut previous = test.pet.position;
        let (mut went_left, mut went_right) = (false, false);
        for _ in 0..20_000 {
            test.frame();
            let position = test.pet.position;
            assert!(is_inside(position, small));
            // On the frame it bounces, it has already turned around.
            let touching_edge = position.x == small.x || position.x == small.top_right().x;
            if position.x > previous.x && !touching_edge {
                assert_eq!(test.pet.facing, Facing::Right);
                went_right = true;
            } else if position.x < previous.x && !touching_edge {
                assert_eq!(test.pet.facing, Facing::Left);
                went_left = true;
            }
            previous = position;
        }
        assert!(went_left && went_right);
    }

    #[test]
    fn survives_an_area_smaller_than_itself() {
        let mut test = Test::new(4);
        test.pet.set_area(Area {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 30.0,
        });
        test.run(60.0);
        assert_eq!(test.pet.position, Point { x: 10.0, y: 20.0 });
    }

    #[test]
    fn relocating_moves_it_and_keeps_it_inside_the_new_area() {
        let mut test = Test::new(4);
        // The same display, measured in bigger points: two thirds the size.
        let smaller = Area {
            width: 1000.0 * 2.0 / 3.0,
            height: 800.0 * 2.0 / 3.0,
            ..SCREEN
        };
        test.pet.relocate(Point { x: 200.0, y: 100.0 }, smaller);
        assert_eq!(test.pet.position, Point { x: 200.0, y: 100.0 });
        // Somewhere that no longer fits is moved inside.
        test.pet.relocate(Point { x: 900.0, y: 700.0 }, smaller);
        assert_eq!(test.pet.position, smaller.top_right());
        // Walks carry on, inside the new area.
        test.run_until_walking();
        test.run(20.0);
        assert!(is_inside(test.pet.position, smaller));
    }

    #[test]
    fn hops_while_walking_but_not_while_idle() {
        let mut test = Test::new(5);
        assert_eq!(test.pet.pose(test.now).position, test.pet.position);
        test.run_until_walking();
        let mut highest: f64 = 0.0;
        for _ in 0..60 {
            test.frame();
            let hop = test.pet.pose(test.now).position.y - test.pet.position.y;
            assert!((0.0..=HOP_HEIGHT).contains(&hop));
            highest = highest.max(hop);
        }
        assert!(highest > 4.5);
    }

    #[test]
    fn does_not_jump_after_the_mac_sleeps() {
        let mut test = Test::new(6);
        test.run_until_walking();
        let before = test.pet.position;
        // Pretend the walk has hours left, then sleep for one hour.
        if let Activity::Walking { until, .. } = &mut test.pet.activity {
            *until += Duration::from_secs(10_000);
        }
        test.now += Duration::from_secs(3600);
        test.pet.update(test.now);
        // At most one longest step, however long the sleep was.
        let furthest = WALK_SPEED * MAX_STEP.as_secs_f64();
        assert!(distance(before, test.pet.position) < furthest + 0.1);
    }

    #[test]
    fn talks_on_every_third_stop_for_three_seconds() {
        let mut test = Test::new(7);
        let mut previous = None;
        test.pet.set_mood(Mood::Working);
        let mut stops = 1; // It begins by idling.
        let mut was_moving = false;
        for _ in 0..30_000 {
            test.frame();
            if was_moving && !test.pet.is_moving() {
                stops += 1;
                assert_eq!(test.speech().is_some(), stops % 3 == 0);
                if stops % 3 == 0 {
                    assert!(lines::WORKING.contains(&test.speech().unwrap()));
                    assert_ne!(test.speech(), previous);
                    previous = test.speech();
                    test.run(2.9);
                    assert!(test.speech().is_some());
                    test.run(0.2);
                    assert_eq!(test.speech(), None);
                }
            }
            was_moving = test.pet.is_moving();
        }
        assert!(stops > 9);
    }

    #[test]
    fn does_not_talk_over_an_announcement() {
        let mut test = Test::new(8);
        test.pet
            .say("Announcement", Duration::from_secs(200), test.now);
        for _ in 0..10_000 {
            test.frame();
            assert_eq!(test.speech(), Some("Announcement"));
        }
    }

    #[test]
    fn warns_then_runs_to_the_target_and_reports_arriving_once() {
        let mut test = Test::new(9);
        let start = test.pet.position;
        let target = Point { x: 500.0, y: 400.0 };
        test.pet.chase(target, SCREEN, test.now);

        // Shakes on the spot first.
        assert_eq!(test.speech(), Some(lines::CHASE));
        assert!(test.pet.is_moving());
        test.run(0.7);
        assert_eq!(test.pet.position, start);
        let shaken = test.pet.pose(test.now).position;
        assert_ne!(shaken, start);
        assert!((shaken.x - start.x).abs() <= SHAKE_DISTANCE);
        assert!((shaken.y - start.y).abs() <= SHAKE_DISTANCE);

        // Then runs at 150 points per second.
        test.run(0.2);
        assert_eq!(test.speech(), None);
        let from = test.pet.position;
        test.run(0.5);
        assert!(test.pet.is_moving());
        let ran = distance(from, test.pet.position);
        assert!((74.0..78.0).contains(&ran), "ran {ran} points");

        // Its middle, not its corner, ends up on the target.
        let mut arrivals = 0;
        while arrivals == 0 {
            arrivals += usize::from(test.frame());
        }
        let half = PET_SIZE / 2.0;
        let corner = Point {
            x: target.x - half,
            y: target.y - half,
        };
        assert_eq!(test.pet.position, corner);
        assert!(!test.pet.is_moving());
        assert_eq!(test.run(30.0), 0);
    }

    #[test]
    fn can_reach_targets_at_the_edge_and_on_another_display() {
        let mut test = Test::new(10);
        // The very corner of the other screen, where close buttons often are.
        let corner = Point {
            x: -1000.0,
            y: 800.0,
        };
        test.pet.chase(corner, LEFT_SCREEN, test.now);
        while !test.frame() {}
        assert!(is_inside(test.pet.position, LEFT_SCREEN));
        assert_eq!(test.pet.facing, Facing::Left);
    }

    #[test]
    fn stays_under_the_mouse_when_a_chase_begins_on_another_display() {
        let mut test = Test::new(17);
        let dragged_to = Point { x: 600.0, y: 300.0 };
        test.pet.pick_up(test.now);
        test.pet.chase(
            Point {
                x: -500.0,
                y: 400.0,
            },
            LEFT_SCREEN,
            test.now,
        );
        test.pet.drag_to(dragged_to);
        assert_eq!(test.pet.position, dragged_to);

        // Once put down, it crosses over and stays on the other display.
        test.pet.put_down(test.now);
        while !test.frame() {}
        for _ in 0..5_000 {
            test.frame();
            assert!(is_inside(test.pet.position, LEFT_SCREEN));
        }
    }

    #[test]
    fn cancelling_a_chase_stops_it_for_good() {
        for wait in [0.4, 1.2] {
            // Once while winding up, once while running.
            let mut test = Test::new(11);
            test.pet
                .chase(Point { x: 900.0, y: 50.0 }, SCREEN, test.now);
            test.run(wait);
            test.pet.cancel_chase(test.now);
            assert!(!test.pet.is_moving());
            assert_ne!(test.speech(), Some(lines::CHASE));
            assert_eq!(test.run(30.0), 0);
        }
    }

    #[test]
    fn cancelling_without_a_chase_does_nothing() {
        let mut test = Test::new(12);
        test.run_until_walking();
        let before = test.pet.activity;
        test.pet.cancel_chase(test.now);
        assert_eq!(test.pet.activity, before);
    }

    #[test]
    fn follows_the_mouse_and_complains_when_held() {
        let mut test = Test::new(13);
        assert!(!test.pet.is_held());
        test.pet.pick_up(test.now);
        assert!(test.pet.is_held());
        test.pet.drag_to(Point { x: 200.0, y: 300.0 });
        assert_eq!(test.pet.position, Point { x: 200.0, y: 300.0 });
        test.run(0.5);
        assert_eq!(test.speech(), None);
        test.run(0.2);
        assert_eq!(test.speech(), Some(lines::HELD));
        test.run(20.0);
        assert_eq!(test.speech(), Some(lines::HELD));

        // It can't be dragged off the screen.
        test.pet.drag_to(Point { x: -50.0, y: 9e9 });
        assert_eq!(test.pet.position, Point { x: 0.0, y: 704.0 });

        test.pet.put_down(test.now);
        assert!(!test.pet.is_held());
        assert!(!test.pet.is_moving());
        assert_ne!(test.speech(), Some(lines::HELD));
        // The mouse no longer moves it.
        test.pet.drag_to(Point { x: 1.0, y: 1.0 });
        assert_eq!(test.pet.position, Point { x: 0.0, y: 704.0 });
    }

    #[test]
    fn picking_it_up_only_delays_a_chase() {
        let target = Point { x: 500.0, y: 400.0 };
        // Picked up before the chase, during the wind-up, and while running.
        for grab_after in [None, Some(0.4), Some(1.2)] {
            let mut test = Test::new(14);
            if let Some(seconds) = grab_after {
                test.pet.chase(target, SCREEN, test.now);
                test.run(seconds);
                test.pet.pick_up(test.now);
            } else {
                test.pet.pick_up(test.now);
                test.pet.chase(target, SCREEN, test.now);
            }
            test.pet.pick_up(test.now); // Again, which should do nothing.
            assert!(test.pet.is_moving());
            assert_eq!(test.run(10.0), 0);

            // Runs straight away, without shaking again first.
            test.pet.put_down(test.now);
            let start = test.pet.position;
            test.run(0.1);
            assert_ne!(test.pet.position, start);
            assert_eq!(test.run(10.0), 1);
        }
    }

    #[test]
    fn a_chase_cancelled_while_held_is_forgotten() {
        let mut test = Test::new(15);
        test.pet
            .chase(Point { x: 500.0, y: 400.0 }, SCREEN, test.now);
        test.pet.pick_up(test.now);
        test.pet.cancel_chase(test.now);
        test.pet.put_down(test.now);
        assert!(!test.pet.is_moving());
        assert_eq!(test.run(30.0), 0);
    }

    #[test]
    fn interrupting_a_chase_to_another_display_does_not_teleport_the_pet() {
        let target = Point {
            x: -500.0,
            y: 400.0,
        };
        // Once during the wind-up and once while running.
        for wait in [0.4, 1.2] {
            let mut test = Test::new(18);
            test.pet.position = Point { x: 800.0, y: 300.0 };
            test.pet.chase(target, LEFT_SCREEN, test.now);
            test.run(wait);
            let before = test.pet.position;
            test.pet.cancel_chase(test.now);
            assert_eq!(test.pet.position, before);

            test.pet.chase(target, LEFT_SCREEN, test.now);
            test.run(wait);
            test.pet.pick_up(test.now);
            let dragged_to = Point { x: 700.0, y: 120.0 };
            test.pet.drag_to(dragged_to);
            assert_eq!(test.pet.position, dragged_to);
        }
    }

    #[test]
    fn cancelling_a_redirected_chase_does_not_teleport_the_pet() {
        let mut test = Test::new(25);
        test.pet.position = Point { x: 50.0, y: 300.0 };
        // It gets well onto the left display, then is called back.
        let left = Point {
            x: -900.0,
            y: 300.0,
        };
        let right = Point { x: 900.0, y: 300.0 };
        test.pet.chase(left, LEFT_SCREEN, test.now);
        test.run(4.0);
        test.pet.chase(right, SCREEN, test.now);
        test.run(0.1);
        let before = test.pet.position;
        assert!(is_inside(before, LEFT_SCREEN));
        test.pet.cancel_chase(test.now);
        assert_eq!(test.pet.position, before);
    }

    #[test]
    fn chasing_again_only_changes_the_destination() {
        let mut test = Test::new(19);
        test.pet.position = Point { x: 0.0, y: 0.0 };
        // The app may repeat the call often, or the window may move.
        let mut arrivals = 0;
        for x in 0..16 {
            let target = Point {
                x: 400.0 + f64::from(x),
                y: 300.0,
            };
            test.pet.chase(target, SCREEN, test.now);
            arrivals += test.run(0.25);
            if arrivals > 0 {
                break;
            }
        }
        assert_eq!(arrivals, 1);
        // It had to go right, having started out facing left.
        assert_eq!(test.pet.facing, Facing::Right);
    }

    #[test]
    fn announcements_survive_a_cancelled_chase_and_a_drag() {
        let mut test = Test::new(20);
        let long = Duration::from_secs(60);
        test.pet
            .chase(Point { x: 900.0, y: 50.0 }, SCREEN, test.now);
        test.pet.say("Announcement", long, test.now);
        test.pet.cancel_chase(test.now);
        assert_eq!(test.speech(), Some("Announcement"));
        test.pet.pick_up(test.now);
        test.run(2.0);
        test.pet.put_down(test.now);
        assert_eq!(test.speech(), Some("Announcement"));
    }

    #[test]
    fn turns_around_at_every_edge() {
        let max = SCREEN.top_right();
        for (x, y) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            let mut test = Test::new(21);
            // Start at the edge it is about to walk into.
            let edge = |direction: f64, max: f64| match direction {
                -1.0 => 0.0,
                1.0 => max,
                _ => max / 2.0,
            };
            let start = Point {
                x: edge(x, max.x),
                y: edge(y, max.y),
            };
            test.pet.position = start;
            test.pet.activity = Activity::Walking {
                since: test.now,
                until: test.now + Duration::from_secs(60),
                velocity: Point {
                    x: x * WALK_SPEED,
                    y: y * WALK_SPEED,
                },
            };
            test.run(1.0);
            let moved = distance(start, test.pet.position);
            assert!(moved > 40.0, "stuck at the edge, moved {moved}");
        }
    }

    #[test]
    fn walks_in_every_direction() {
        let mut test = Test::new(22);
        let (mut right, mut up) = (0, 0);
        for _ in 0..200 {
            test.pet.start_walking(test.now);
            if let Activity::Walking { velocity, .. } = test.pet.activity {
                right += u32::from(velocity.x > 0.0);
                up += u32::from(velocity.y > 0.0);
            }
        }
        // About half should go each way.
        assert!((70..130).contains(&right));
        assert!((70..130).contains(&up));
    }

    #[test]
    fn a_display_change_moves_it_back_once_it_is_free() {
        let smaller = Area {
            width: 500.0,
            height: 400.0,
            ..SCREEN
        };
        let mut test = Test::new(23);
        let dragged_to = Point { x: 800.0, y: 600.0 };
        test.pet.pick_up(test.now);
        test.pet.drag_to(dragged_to);
        test.pet.set_area(smaller);
        // It doesn't jump out of the user's hand...
        assert_eq!(test.pet.position, dragged_to);
        // ...but is never left off the screen.
        test.pet.put_down(test.now);
        assert!(is_inside(test.pet.position, smaller));

        // Walking pets move straight away.
        let mut test = Test::new(24);
        test.run_until_walking();
        test.pet.position = dragged_to;
        test.pet.set_area(smaller);
        assert!(is_inside(test.pet.position, smaller));
    }

    #[test]
    fn moves_back_inside_when_the_display_shrinks() {
        let mut test = Test::new(16);
        test.pet.position = Point { x: 900.0, y: 700.0 };
        let smaller = Area {
            width: 500.0,
            height: 400.0,
            ..SCREEN
        };
        test.pet.set_area(smaller);
        assert!(is_inside(test.pet.position, smaller));
    }
}
