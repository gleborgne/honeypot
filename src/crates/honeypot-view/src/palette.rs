//! The colors of `DESIGN.md`, by role (kebab-case there, SCREAMING_SNAKE here). A role is not a
//! color: the active [`crate::theme::Theme`] says which one it is. Do not write a hex value
//! anywhere else.

/// A role: what the color is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color(u8);

impl Color {
    /// Its place in the colors of a theme.
    pub(crate) fn index(self) -> usize {
        self.0.into()
    }

    /// Its name in `DESIGN.md`.
    pub fn name(self) -> &'static str {
        NAMES[self.index()]
    }

    pub fn all() -> impl Iterator<Item = Self> {
        (0..COUNT as u8).map(Self)
    }
}

/// Each role: its name, its color in the light theme, then in the dark one.
macro_rules! colors {
    ($($(#[$doc:meta])* $token:ident, $name:literal, $light:literal, $dark:literal;)*) => {
        #[repr(u8)]
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        enum Place { $($token),* }

        $($(#[$doc])* pub const $token: Color = Color(Place::$token as u8);)*

        pub(crate) const COUNT: usize = [$($name),*].len();
        const NAMES: [&str; COUNT] = [$($name),*];
        pub(crate) const LIGHT: [u32; COUNT] = [$($light),*];
        pub(crate) const DARK: [u32; COUNT] = [$($dark),*];
    };
}

colors! {
    BG, "bg", 0xF6F5F1, 0x161513;
    SURFACE, "surface", 0xFFFFFF, 0x201F1C;
    SURFACE_SOFT, "surface-soft", 0xFCFBF8, 0x1B1A17;
    SURFACE_MUTED, "surface-muted", 0xF1EFE9, 0x2D2B27;
    /// The line of a group of projects.
    GROUP_BG, "group-bg", 0xFAF8F4, 0x262420;
    TEXT, "text", 0x1C1B19, 0xECE9E2;
    TEXT_STRONG_MUTED, "text-strong-muted", 0x3D3A34, 0xCFCABF;
    TEXT_SUBTLE, "text-subtle", 0x6A665E, 0xA8A398;
    PLACEHOLDER, "placeholder", 0x76726A, 0x9A958A;
    BORDER, "border", 0xE4E1D9, 0x37342E;
    BORDER_STRONG, "border-strong", 0xD6D2C8, 0x4C483F;
    /// Between the home tab and the others, and between two panes.
    PANE_LINE, "pane-line", 0xC9C4B8, 0x575248;
    ACCENT, "accent", 0xE9A422, 0xE9A422;
    /// Text and icons on `accent`.
    ON_ACCENT, "on-accent", 0x1C1B19, 0x1C1B19;
    ACCENT_TEXT_ON_SOFT, "accent-text-on-soft", 0x5A3A00, 0xF3CD83;
    /// Primary button background on hover: `text`, one step quieter.
    PRIMARY_HOVER, "primary-hover", 0x3A3833, 0xD2CDC1;
    /// Keyboard focus ring (DESIGN.md "Focus"): drawn outside a gap, so it shows on any fill.
    FOCUS_RING, "focus-ring", 0x1C1B19, 0xECE9E2;
    /// What floats over the screen to say something: tooltips, notices. Dark in every theme.
    INVERSE, "inverse", 0x1C1B19, 0x3B3831;
    ON_INVERSE, "on-inverse", 0xFFFFFF, 0xF4F1EA;
    INVERSE_MUTED, "inverse-muted", 0xD6D2C8, 0xCFCABF;
    INVERSE_HOVER, "inverse-hover", 0x3D3A34, 0x504C43;
    /// Behind a dialog (see-through) and behind an enlarged picture.
    SCRIM, "scrim", 0x000000, 0x000000;
    ON_SCRIM, "on-scrim", 0xFFFFFF, 0xFFFFFF;
    LINK, "link", 0x7A4B00, 0xD9BE95;
    LINK_HOVER, "link-hover", 0x4F3000, 0xF0DDBD;
    RUNNING, "running", 0x3E7BFA, 0x6C9BFF;
    RUNNING_BG, "running-bg", 0xEEF4FF, 0x1D2940;
    RUNNING_TEXT, "running-text", 0x23468F, 0xA9C4FF;
    WRITE, "write", 0x2F5FC4, 0x8AB0FF;
    SUCCESS, "success", 0x2F7D4F, 0x5FB882;
    SUCCESS_BG, "success-bg", 0xE3F1E8, 0x1C3326;
    SUCCESS_TEXT, "success-text", 0x1F5A37, 0x92D6AC;
    DANGER, "danger", 0x9A2C20, 0xF08C7E;
    DANGER_BG, "danger-bg", 0xFBECEA, 0x3D211D;
    DANGER_BORDER, "danger-border", 0xE0B4AE, 0x7A3E36;
    DIFF_ADD_BG, "diff-add-bg", 0xE9F4EC, 0x1A2E22;
    CODE_TYPE, "code-type", 0x6B3FA0, 0xC5A3F0;
    CODE_FUNCTION, "code-function", 0x0B5F6E, 0x72C7D6;
    /// Decision inbox and steps of a recipe: backgrounds of the round icons.
    KIND_QUESTION_BG, "kind-question-bg", 0xE3ECFF, 0x22304D;
    KIND_REVIEW_BG, "kind-review-bg", 0xEDE6FF, 0x322A47;
    KIND_REVIEW_TEXT, "kind-review-text", 0x4E3591, 0xCBB8F7;
    KIND_LOOP_BG, "kind-loop-bg", 0xFBEFD6, 0x3A2D14;
    /// What the human says, in the conversation of a task.
    BUBBLE_YOU, "bubble-you", 0xDCE8FF, 0x26375A;
    /// Quieter text on `honey`.
    ON_ACCENT_MUTED, "on-accent-muted", 0x3D3A34, 0x3D3A34;
    /// The strong blue behind a task that goes on without the human, as `honey` is behind one
    /// that waits for them.
    GOING, "going", 0x2F5FC4, 0x26375A;
    ON_GOING, "on-going", 0xFFFFFF, 0xF4F1EA;
    ON_GOING_MUTED, "on-going-muted", 0xDCE8FF, 0xCFDCF7;
    /// Card of a task that waits for the human ("your-turn").
    YOUR_TURN_BG, "your-turn-bg", 0xFEF0C7, 0x382B13;
    YOUR_TURN_BORDER, "your-turn-border", 0xF3D98A, 0x6A5220;
    /// The banner of an editor whose changes are not saved.
    UNSAVED_BG, "unsaved-bg", 0xFFF8E8, 0x2F2614;
    /// Behind the task that waits for the human. Also the honeycomb of the first-launch guide, the
    /// only place where honey is a decoration: it is the brand there, and nothing waits for the
    /// human yet. From `honey` to `honey-deep` in a
    /// cell, to `honey-end` over the whole welcome page. The text on them is `on-accent`.
    HONEY, "honey", 0xF8B806, 0xF8B806;
    HONEY_DEEP, "honey-deep", 0xF59709, 0xF59709;
    HONEY_END, "honey-end", 0xF58207, 0xF58207;
    /// Behind the steps of the guide.
    HONEY_PAGE, "honey-page", 0xFEF7E4, 0x211C11;
    /// An empty cell on `honey-page`.
    HONEY_CELL, "honey-cell", 0xFBEBC2, 0x342A15;
    HONEY_LINE, "honey-line", 0xE6D6A8, 0x4E4122;
    HONEY_EDGE, "honey-edge", 0xD9C48F, 0x7A6532;
    /// Where a folder can be dropped.
    HONEY_DROP, "honey-drop", 0xFFFBF0, 0x282213;
    /// The cells of the welcome page that hold something, and the sign of a ready agent.
    HONEY_LOGO, "honey-logo", 0xFFFDF6, 0xFFFDF6;
    HONEY_FULL, "honey-full", 0xFFE9B0, 0xFFE9B0;
    HONEY_READY, "honey-ready", 0x2F7D4F, 0x2F7D4F;
}

// Roles that always share the color of another one.
pub const DIFF_ADD_FG: Color = SUCCESS_TEXT;
pub const DIFF_DEL_BG: Color = DANGER_BG;
pub const DIFF_DEL_FG: Color = DANGER;
/// Words of the source code. Each one stays readable on the green and red of a diff.
pub const CODE_KEYWORD: Color = WRITE;
pub const CODE_STRING: Color = SUCCESS_TEXT;
pub const CODE_COMMENT: Color = TEXT_SUBTLE;
pub const CODE_VALUE: Color = LINK;
pub const CODE_PROPERTY: Color = RUNNING_TEXT;
/// What is said to the human, in the conversation of a task.
pub const BUBBLE: Color = SURFACE_MUTED;
