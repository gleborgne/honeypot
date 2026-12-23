//! The colors of `DESIGN.md`, as `0xRRGGBB` (kebab-case there, SCREAMING_SNAKE here). Do not
//! write a hex value anywhere else.

// Colors (DESIGN.md "Color tokens").
pub const BG: u32 = 0xF6F5F1;
pub const SURFACE: u32 = 0xFFFFFF;
pub const SURFACE_SOFT: u32 = 0xFCFBF8;
pub const SURFACE_MUTED: u32 = 0xF1EFE9;
/// The line of a group of projects.
pub const GROUP_BG: u32 = 0xFAF8F4;
pub const TEXT: u32 = 0x1C1B19;
pub const TEXT_STRONG_MUTED: u32 = 0x3D3A34;
pub const TEXT_SUBTLE: u32 = 0x6A665E;
pub const PLACEHOLDER: u32 = 0x76726A;
pub const BORDER: u32 = 0xE4E1D9;
pub const BORDER_STRONG: u32 = 0xD6D2C8;
/// Between the home tab and the others, and between two panes.
pub const PANE_LINE: u32 = 0xC9C4B8;
pub const ACCENT: u32 = 0xE9A422;
/// Primary button background on hover: `text`, one step lighter.
pub const PRIMARY_HOVER: u32 = 0x3A3833;
/// Keyboard focus ring (DESIGN.md "Focus"): drawn outside a white gap, so it shows on any fill.
pub const FOCUS_RING: u32 = 0x1C1B19;
pub const LINK: u32 = 0x7A4B00;
pub const LINK_HOVER: u32 = 0x4F3000;
pub const RUNNING: u32 = 0x3E7BFA;
pub const RUNNING_BG: u32 = 0xEEF4FF;
pub const RUNNING_TEXT: u32 = 0x23468F;
pub const WRITE: u32 = 0x2F5FC4;
pub const SUCCESS: u32 = 0x2F7D4F;
pub const SUCCESS_BG: u32 = 0xE3F1E8;
pub const SUCCESS_TEXT: u32 = 0x1F5A37;
pub const DANGER: u32 = 0x9A2C20;
pub const DANGER_BG: u32 = 0xFBECEA;
pub const DANGER_BORDER: u32 = 0xE0B4AE;
pub const ACCENT_TEXT_ON_SOFT: u32 = 0x5A3A00;
pub const DIFF_ADD_BG: u32 = 0xE9F4EC;
pub const DIFF_ADD_FG: u32 = SUCCESS_TEXT;
pub const DIFF_DEL_BG: u32 = DANGER_BG;
pub const DIFF_DEL_FG: u32 = DANGER;
/// Words of the source code. Each one stays readable on the green and red of a diff.
pub const CODE_KEYWORD: u32 = WRITE;
pub const CODE_STRING: u32 = SUCCESS_TEXT;
pub const CODE_COMMENT: u32 = TEXT_SUBTLE;
pub const CODE_VALUE: u32 = LINK;
pub const CODE_TYPE: u32 = 0x6B3FA0;
pub const CODE_FUNCTION: u32 = 0x0B5F6E;
pub const CODE_PROPERTY: u32 = RUNNING_TEXT;
/// Decision inbox: question and review icon backgrounds.
pub const KIND_QUESTION_BG: u32 = 0xE3ECFF;
pub const KIND_REVIEW_BG: u32 = 0xEDE6FF;
/// What is said to the human, then what the human says, in the conversation of a task.
pub const BUBBLE: u32 = SURFACE_MUTED;
pub const BUBBLE_YOU: u32 = 0xDCE8FF;
/// Card of a task that waits for the human ("your-turn").
pub const YOUR_TURN_BG: u32 = 0xFDF1DB;
