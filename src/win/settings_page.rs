//! The Settings window's page: where everything goes, and painting the
//! words, cards and number boxes onto it. Laid out as on the Mac.
//!
//! `settings_window.rs` makes the controls and handles what the user does;
//! this file only measures and draws. Everything is in DIPs, measured from
//! the top left of the page (which may be scrolled; see `scroller.rs`).

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::logic::settings::Settings;
use crate::logic::settings_form::{self as form, CHASE_CHOICES, FACE_CHOICES, NUMBERS, RowText};
use crate::win::controls::{MENU_ARROW_ROOM, MENU_BUTTON_PADDING, SWITCH_SIZE};
use crate::win::draw::{self, Align, Canvas, Font, Painter, Typeface};
use crate::win::pet_image::PetPicture;
use crate::win::page::{
    self, CARD_INSET, Card, HEADING_FONT, NOTE_FONT, PAGE_PADDING, ROW_TITLE_FONT,
    SUBTITLE_FONT, TITLE_FONT,
};
use crate::win::theme::{self, Colour};

pub const CARD_WIDTH: f32 = 420.0;
pub const PAGE_WIDTH: f32 = CARD_WIDTH + 2.0 * PAGE_PADDING;
/// Space above the heading. Less than the sides, as the title bar is
/// already above it.
const TOP_PADDING: f32 = 16.0;
/// Space above and below the words in a row of a card.
const ROW_PADDING: f32 = 10.0;
/// The widest a note under a row's title gets before wrapping.
const NOTE_WIDTH: f32 = 230.0;
/// The least space between a row's words and its controls.
const WORDS_GAP: f32 = 12.0;
/// Space between one section's card and the next section's title.
const SECTION_SPACING: f32 = 22.0;
/// Space between a section's title and its card.
const HEADING_GAP: f32 = 8.0;

/// The parts of a number row: [−] [ 25 ] [+] minutes
const STEP_SIZE: f32 = 26.0;
const FIELD_WIDTH: f32 = 48.0;
const FIELD_HEIGHT: f32 = 26.0;
const PART_GAP: f32 = 4.0;
const UNIT_GAP: f32 = 10.0;
/// The width of the word after a number box ("minutes"), so the boxes line
/// up, as on the Mac.
const UNIT_WIDTH: f32 = 92.0;
const NUMBER_ROW_WIDTH: f32 =
    STEP_SIZE + PART_GAP + FIELD_WIDTH + PART_GAP + STEP_SIZE + UNIT_GAP + UNIT_WIDTH;
/// How round a number box's corners are.
const FIELD_RADIUS: f32 = 7.0;

const MENU_HEIGHT: f32 = 26.0;

/// The small buttons ("Remove", "Add App…"): their height, and the space
/// either side of their words, as on the Mac.
const SMALL_BUTTON_HEIGHT: f32 = 26.0;
const SMALL_BUTTON_PADDING: f32 = 12.0;
/// Space between an app's Remove button and its switch.
const APP_CONTROLS_GAP: f32 = 8.0;
/// The box that previews the pet's picture: its size, the space between its
/// edge and the picture, and how round its corners are, as on the Mac.
const WELL_SIZE: f32 = 72.0;
const WELL_INSET: f32 = 8.0;
const WELL_RADIUS: f32 = 14.0;
/// Space between the box and the words beside it, between the words and
/// the buttons under them, and between those two buttons.
const WELL_GAP: f32 = 14.0;
const PICTURE_BUTTONS_ABOVE: f32 = 8.0;
const PICTURE_BUTTONS_GAP: f32 = 6.0;

/// Space above and below the "Add App…" button.
const ADD_BUTTON_ABOVE: f32 = 12.0;
const ADD_BUTTON_BELOW: f32 = 8.0;

/// The number boxes' text, and the words on the menu button.
pub const FIELD_FONT: Font = Font {
    face: Typeface::Text,
    size: 13.0,
    weight: draw::MEDIUM,
    spacing: 0.0,
};
/// The words on the small buttons.
pub const SMALL_BUTTON_FONT: Font = Font {
    face: Typeface::Text,
    size: 12.0,
    weight: draw::SEMIBOLD,
    spacing: 0.0,
};

/// The on/off switches for the timer and pet. (Each app on the list has
/// its own switch too; see `AppControls`.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    AutoStart,
    Sound,
    ShowPet,
}

impl Switch {
    pub const ALL: [Self; 3] = [Self::AutoStart, Self::Sound, Self::ShowPet];

    pub fn is_on(self, settings: &Settings) -> bool {
        match self {
            Self::AutoStart => settings.auto_start,
            Self::Sound => settings.sound,
            Self::ShowPet => settings.show_pet,
        }
    }

    pub fn set(self, settings: &mut Settings, on: bool) {
        match self {
            Self::AutoStart => settings.auto_start = on,
            Self::Sound => settings.sound = on,
            Self::ShowPet => settings.show_pet = on,
        }
    }

    pub fn text(self) -> RowText {
        match self {
            Self::AutoStart => form::AUTO_START,
            Self::Sound => form::SOUND,
            Self::ShowPet => form::SHOW_PET,
        }
    }

    /// What a screen reader calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::AutoStart => form::AUTO_START_SWITCH,
            Self::Sound => form::SOUND_SWITCH,
            Self::ShowPet => form::SHOW_PET.title,
        }
    }

    fn position(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// One number row's controls.
pub struct NumberControls {
    pub minus: HWND,
    pub field: HWND,
    pub plus: HWND,
}

/// One app's row's controls.
pub struct AppControls {
    pub remove: HWND,
    pub switch: HWND,
}

/// The window's controls, to place them.
pub struct Parts<'a> {
    pub numbers: &'a [NumberControls],
    /// In the order of `Switch::ALL`.
    pub switches: &'a [HWND],
    pub chase: HWND,
    /// The "Choose…" and "Use Default" buttons by the pet's picture.
    pub choose_picture: HWND,
    pub use_default_picture: HWND,
    /// The "Picture faces" menu.
    pub faces: HWND,
    pub apps: &'a [AppControls],
    pub add: HWND,
}

/// What a row of a card holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKind {
    /// A number box, by its position in `NUMBERS`.
    Number(usize),
    Switch(Switch),
    /// The "Chase apps" menu.
    Chase,
    /// The pet's picture, with its buttons.
    Picture,
    /// The "Picture faces" menu.
    Faces,
    /// An app the pet chases, by its position in the list.
    App(usize),
    /// Said in place of the list when it is empty.
    NoApps,
}

/// The sections, top to bottom: their title and their rows.
fn sections(apps: usize) -> [(&'static str, Vec<RowKind>); 3] {
    let app_rows = if apps == 0 {
        vec![RowKind::NoApps]
    } else {
        (0..apps).map(RowKind::App).collect()
    };
    [
        (
            form::TIMER_HEADING,
            vec![
                RowKind::Number(0),
                RowKind::Number(1),
                RowKind::Number(2),
                RowKind::Number(3),
                RowKind::Switch(Switch::AutoStart),
                RowKind::Switch(Switch::Sound),
            ],
        ),
        (
            form::PET_HEADING,
            vec![
                RowKind::Switch(Switch::ShowPet),
                RowKind::Chase,
                RowKind::Picture,
                RowKind::Faces,
            ],
        ),
        (form::APPS_HEADING, app_rows),
    ]
}

/// Words painted onto the page.
#[derive(Clone, Debug)]
struct Words {
    text: String,
    font: Font,
    colour: Colour,
    area: D2D_RECT_F,
    /// Whether it wraps onto more lines, starting at the top. Otherwise it
    /// is one line, centred up and down, ending in "…" if it is too long.
    wraps: bool,
}

/// Where everything goes.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    words: Vec<Words>,
    headings: Vec<(&'static str, D2D_RECT_F)>,
    cards: Vec<Card>,
    /// The box drawn around each number's text box.
    pub fields: Vec<D2D_RECT_F>,
    /// The box the pet's picture is previewed in.
    pub well: D2D_RECT_F,
    /// Where each control goes, without its room for the focus ring.
    pub controls: Vec<(HWND, D2D_RECT_F)>,
    /// How tall the whole page is.
    pub height: f32,
}

impl Layout {
    /// Where a control goes, if it is on the page.
    pub fn area_of(&self, control: HWND) -> Option<D2D_RECT_F> {
        self.controls
            .iter()
            .find(|(placed, _)| *placed == control)
            .map(|(_, area)| *area)
    }
}

/// Works out where everything on the page goes, for `settings`.
pub fn lay_out(painter: &Painter, parts: &Parts, settings: &Settings) -> Layout {
    let mut layout = Layout::default();
    let mut all_words = Vec::new();
    let mut words = |text: &str, font, colour, area, wraps| {
        all_words.push(Words {
            text: text.to_owned(),
            font,
            colour,
            area,
            wraps,
        });
    };
    let left = PAGE_PADDING;
    let mut y = TOP_PADDING;

    // The heading and the line under it.
    let title_height = painter.measure("Settings", TITLE_FONT).1;
    words(
        "Settings",
        TITLE_FONT,
        Colour::Ink,
        draw::rect(left, y, CARD_WIDTH, title_height),
        false,
    );
    y += title_height + 2.0;
    let subtitle_height = painter.measure(form::SUBTITLE, SUBTITLE_FONT).1;
    words(
        form::SUBTITLE,
        SUBTITLE_FONT,
        Colour::Muted,
        draw::rect(left, y, CARD_WIDTH, subtitle_height),
        false,
    );
    y += subtitle_height + SECTION_SPACING;

    // Each menu button is as wide as its longest choice.
    let menu_width = |choices: &[&str]| {
        (choices
            .iter()
            .map(|title| painter.measure(title, FIELD_FONT).0)
            .fold(0.0, f32::max)
            + 2.0 * MENU_BUTTON_PADDING
            + MENU_ARROW_ROOM)
            .ceil()
    };
    let chase_width = menu_width(&CHASE_CHOICES.map(|(title, _)| title));
    let faces_width = menu_width(&FACE_CHOICES.map(|(title, _)| title));
    let small_button = |words: &str| {
        (painter.measure(words, SMALL_BUTTON_FONT).0 + 2.0 * SMALL_BUTTON_PADDING).ceil()
    };
    let remove_width = small_button(form::REMOVE);
    let app_controls_width = remove_width + APP_CONTROLS_GAP + SWITCH_SIZE.0;
    let heading_height = painter.measure("TIMER", HEADING_FONT).1;
    let title_line = painter.measure("Focus", ROW_TITLE_FONT).1;
    let field_line = painter.measure("0", FIELD_FONT).1.ceil();

    for (section, (heading, rows)) in sections(settings.hostile_apps.len()).iter().enumerate() {
        if section > 0 {
            y += SECTION_SPACING;
        }
        layout
            .headings
            .push((heading, draw::rect(left, y, CARD_WIDTH, heading_height)));
        y += heading_height + HEADING_GAP;

        let mut card = Card {
            area: draw::rect(left, y, CARD_WIDTH, 0.0),
            dividers: Vec::new(),
        };
        let right = left + CARD_WIDTH - CARD_INSET;
        for (row, kind) in rows.iter().enumerate() {
            if row > 0 {
                card.dividers.push(y);
            }
            if *kind == RowKind::Picture {
                // The picture's box on the left, and its title, a hint and
                // the buttons next to it, as on the Mac.
                let well_left = left + CARD_INSET;
                let side_left = well_left + WELL_SIZE + WELL_GAP;
                let side_width = right - side_left;
                let note_width = NOTE_WIDTH.min(side_width);
                let note_height = painter.measure_wrapped(form::PICTURE.note, NOTE_FONT, note_width);
                let buttons_below = title_line + 2.0 + note_height + PICTURE_BUTTONS_ABOVE;
                let side_height = buttons_below + SMALL_BUTTON_HEIGHT;
                let row_height = 2.0 * ROW_PADDING + WELL_SIZE.max(side_height);
                layout.well = draw::rect(
                    well_left,
                    y + (row_height - WELL_SIZE) / 2.0,
                    WELL_SIZE,
                    WELL_SIZE,
                );
                let side_top = y + (row_height - side_height) / 2.0;
                words(
                    form::PICTURE.title,
                    ROW_TITLE_FONT,
                    Colour::Ink,
                    draw::rect(side_left, side_top, side_width, title_line),
                    false,
                );
                words(
                    form::PICTURE.note,
                    NOTE_FONT,
                    Colour::Muted,
                    draw::rect(side_left, side_top + title_line + 2.0, note_width, note_height),
                    true,
                );
                let buttons_top = side_top + buttons_below;
                let choose_width = small_button(form::CHOOSE_PICTURE);
                layout.controls.push((
                    parts.choose_picture,
                    draw::rect(side_left, buttons_top, choose_width, SMALL_BUTTON_HEIGHT),
                ));
                layout.controls.push((
                    parts.use_default_picture,
                    draw::rect(
                        side_left + choose_width + PICTURE_BUTTONS_GAP,
                        buttons_top,
                        small_button(form::USE_DEFAULT_PICTURE),
                        SMALL_BUTTON_HEIGHT,
                    ),
                ));
                y += row_height;
                continue;
            }
            let app = match kind {
                RowKind::App(index) => settings.hostile_apps.get(*index),
                _ => None,
            };
            let (title, note): (&str, Option<&str>) = match kind {
                RowKind::Number(index) => (NUMBERS[*index].name, None),
                RowKind::Switch(switch) => (switch.text().title, Some(switch.text().note)),
                RowKind::Chase => (form::CHASE_APPS.title, Some(form::CHASE_APPS.note)),
                RowKind::Faces => (form::PICTURE_FACES.title, Some(form::PICTURE_FACES.note)),
                // Laid out above.
                RowKind::Picture => ("", None),
                // The program's file name is how the pet recognises it.
                RowKind::App(_) => app.map_or(("", None), |app| (&app.name, Some(&app.bundle_id))),
                RowKind::NoApps => (form::NO_APPS.title, Some(form::NO_APPS.note)),
            };
            let (control_width, control_height) = match kind {
                RowKind::Number(_) => (NUMBER_ROW_WIDTH, FIELD_HEIGHT),
                RowKind::Switch(_) => SWITCH_SIZE,
                RowKind::Chase => (chase_width, MENU_HEIGHT),
                RowKind::Faces => (faces_width, MENU_HEIGHT),
                RowKind::App(_) => (app_controls_width, SMALL_BUTTON_HEIGHT),
                RowKind::NoApps | RowKind::Picture => (0.0, 0.0),
            };
            let words_width = CARD_WIDTH - 2.0 * CARD_INSET - control_width - WORDS_GAP;
            let note_width = NOTE_WIDTH.min(words_width);
            // An app's file name stays on one line, ending in "…" if long.
            let note_wraps = !matches!(kind, RowKind::App(_));
            let note_height = note.map_or(0.0, |note| {
                if note_wraps {
                    painter.measure_wrapped(note, NOTE_FONT, note_width)
                } else {
                    painter.measure(note, NOTE_FONT).1
                }
            });
            let words_height = title_line + note.map_or(0.0, |_| 2.0 + note_height);
            let row_height = 2.0 * ROW_PADDING + words_height.max(control_height);

            // The words on the left and the controls on the right, both
            // centred up and down in the row.
            let words_top = y + (row_height - words_height) / 2.0;
            let words_left = left + CARD_INSET;
            words(
                title,
                ROW_TITLE_FONT,
                Colour::Ink,
                draw::rect(words_left, words_top, words_width, title_line),
                false,
            );
            if let Some(note) = note {
                let width = if note_wraps { note_width } else { words_width };
                words(
                    note,
                    NOTE_FONT,
                    Colour::Muted,
                    draw::rect(words_left, words_top + title_line + 2.0, width, note_height),
                    note_wraps,
                );
            }
            let middle = y + row_height / 2.0;
            let centred =
                |x: f32, width: f32, height: f32| draw::rect(x, middle - height / 2.0, width, height);
            match kind {
                RowKind::Number(index) => {
                    let parts = &parts.numbers[*index];
                    let mut x = right - NUMBER_ROW_WIDTH;
                    layout.controls.push((parts.minus, centred(x, STEP_SIZE, STEP_SIZE)));
                    x += STEP_SIZE + PART_GAP;
                    layout.fields.push(centred(x, FIELD_WIDTH, FIELD_HEIGHT));
                    // Windows' text box sits inside the box drawn for it,
                    // one line tall, so the number is centred in the box.
                    layout
                        .controls
                        .push((parts.field, centred(x + 4.0, FIELD_WIDTH - 8.0, field_line)));
                    x += FIELD_WIDTH + PART_GAP;
                    layout.controls.push((parts.plus, centred(x, STEP_SIZE, STEP_SIZE)));
                    x += STEP_SIZE + UNIT_GAP;
                    words(
                        NUMBERS[*index].unit,
                        NOTE_FONT,
                        Colour::Muted,
                        centred(x, UNIT_WIDTH, row_height - 2.0 * ROW_PADDING),
                        false,
                    );
                }
                RowKind::Switch(switch) => {
                    let (width, height) = SWITCH_SIZE;
                    layout.controls.push((
                        parts.switches[switch.position()],
                        centred(right - width, width, height),
                    ));
                }
                RowKind::Chase => {
                    layout.controls.push((
                        parts.chase,
                        centred(right - chase_width, chase_width, MENU_HEIGHT),
                    ));
                }
                RowKind::Faces => {
                    layout.controls.push((
                        parts.faces,
                        centred(right - faces_width, faces_width, MENU_HEIGHT),
                    ));
                }
                RowKind::App(index) => {
                    if let Some(app) = parts.apps.get(*index) {
                        let (width, height) = SWITCH_SIZE;
                        layout
                            .controls
                            .push((app.switch, centred(right - width, width, height)));
                        let x = right - app_controls_width;
                        layout.controls.push((
                            app.remove,
                            centred(x, remove_width, SMALL_BUTTON_HEIGHT),
                        ));
                    }
                }
                RowKind::NoApps | RowKind::Picture => {}
            }
            y += row_height;
        }
        card.area.bottom = y;
        layout.cards.push(card);
    }

    // Under the app list: the button to add one, and the warning.
    y += ADD_BUTTON_ABOVE;
    let add_width = small_button(form::ADD_APP);
    layout
        .controls
        .push((parts.add, draw::rect(left, y, add_width, SMALL_BUTTON_HEIGHT)));
    y += SMALL_BUTTON_HEIGHT + ADD_BUTTON_BELOW;
    let warning_height = painter.measure_wrapped(form::APPS_WARNING, NOTE_FONT, CARD_WIDTH);
    words(
        form::APPS_WARNING,
        NOTE_FONT,
        Colour::Muted,
        draw::rect(left, y, CARD_WIDTH, warning_height),
        true,
    );
    y += warning_height;

    layout.words = all_words;
    layout.height = (y + PAGE_PADDING).ceil();
    layout
}

/// Paints the page: the headings, cards, words, number boxes and the
/// picture's box. `focused_field` is the number box being typed in, if
/// any, and `picture` the pet's picture, for its box.
pub fn paint(
    canvas: &Canvas,
    layout: &Layout,
    focused_field: Option<usize>,
    picture: Option<&PetPicture>,
    dark: bool,
) {
    for (text, area) in &layout.headings {
        page::draw_heading(canvas, text, area.left, area.top, area.bottom - area.top, dark);
    }
    for card in &layout.cards {
        page::draw_card(canvas, card, dark);
    }
    for words in &layout.words {
        let colour = theme::d2d(words.colour, dark, 1.0);
        if words.wraps {
            canvas.paragraph(&words.text, words.font, colour, words.area);
        } else {
            canvas.text(&words.text, words.font, colour, words.area, Align::Left);
        }
    }
    for (index, area) in layout.fields.iter().enumerate() {
        canvas.rounded_rect(*area, FIELD_RADIUS, theme::d2d(Colour::Surface2, dark, 1.0));
        // A green outline while typing in it, as Windows' own boxes have a
        // coloured line while in use.
        let (colour, width) = if focused_field == Some(index) {
            (Colour::Moss, 1.5)
        } else {
            (Colour::Line, 1.0)
        };
        canvas.rounded_outline(
            draw::inset(*area, width / 2.0),
            FIELD_RADIUS - width / 2.0,
            theme::d2d(colour, dark, 1.0),
            width,
        );
    }

    // The picture's box, with the picture shown the way it faces, unflipped.
    let well = draw::inset(layout.well, 0.5);
    canvas.rounded_rect(well, WELL_RADIUS, theme::d2d(Colour::Surface2, dark, 1.0));
    canvas.rounded_outline(well, WELL_RADIUS, theme::d2d(Colour::Line, dark, 1.0), 1.0);
    if let Some(picture) = picture {
        picture.draw(canvas, draw::inset(layout.well, WELL_INSET), false);
    }
}
