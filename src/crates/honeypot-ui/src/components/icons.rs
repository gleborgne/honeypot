//! Icons: the Lucide set shipped by `gpui-kit-assets`, embedded one by one.
//!
//! Every icon the app draws is an [`AppIcon`]. The `app_icons!` list below is the single source:
//! it names the variant, picks the Lucide SVG and embeds only that SVG ([`AppAssets`]). A test
//! loads every variant, so an icon cannot render blank.
//!
//! Sizes (DESIGN.md "Icons"): 16 px next to body text and in icon buttons, 14 px in chips and
//! meta lines, 20 px in round badges, 28 px in empty states.

use gpui_kit::assets::{Assets, IconName};
use gpui_kit::component::Icon;
use gpui_kit::*;

pub use honeypot_view::style::AppIcon;

use crate::motion;
use crate::theme::{self, c};

/// Icon next to body text, and inside an icon button.
pub const ICON: f32 = 16.0;
/// Icon in a chip or a meta line.
pub const ICON_SMALL: f32 = 14.0;
/// Icon of an empty state.
pub const ICON_EMPTY: f32 = 28.0;
/// Side of an icon button.
pub const ICON_BUTTON: f32 = 28.0;

macro_rules! app_icons {
    ($($variant:ident => $lucide:ident),* $(,)?) => {
        gpui_kit::assets::icon_assets!(ExtraIcons, [$($lucide),*]);

        /// The Lucide icon drawn.
        pub fn lucide(icon: AppIcon) -> IconName {
            match icon {
                    $(AppIcon::$variant => IconName::$lucide),*
            }
        }
    };
}

app_icons! {
    // Decision kinds (inbox).
    Permission => ShieldQuestionMark,
    Question => MessageCircleQuestionMark,
    Plan => ClipboardList,
    Diff => FileDiff,
    Failure => TriangleAlert,
    Proposal => Lightbulb,
    // Stall alerts: the stuck-task card and badge, the overdue marker, "dismiss".
    Stuck => OctagonAlert,
    Overdue => ClockAlert,
    DismissAlert => EyeOff,
    // States.
    Check => Check,
    CircleCheck => CircleCheck,
    CircleX => CircleX,
    CircleTodo => Circle,
    CircleAlert => CircleAlert,
    Kept => CircleMinus,
    StateWaitingSlot => Hourglass,
    Quiet => BellOff,
    Bell => Bell,
    Private => Lock,
    Longer => Maximize2,
    // Points: the lines they are about, and when they leave.
    CodePlace => FileCode,
    Tests => FlaskConical,
    NextBatch => ListEnd,
    InReview => MessageSquareReply,
    // A review by an agent: ask for one, and the page of the roles.
    AskReview => ScanEye,
    Team => Users,
    // Row actions.
    OpenTask => SquareArrowOutUpRight,
    Ide => CodeXml,
    Terminal => SquareTerminal,
    FolderOpen => FolderOpen,
    Copy => Copy,
    Refresh => RefreshCw,
    Close => X,
    Reopen => ArchiveRestore,
    Snooze => AlarmClock,
    WakeUp => ArchiveRestore,
    Archive => Archive,
    Rollback => Undo2,
    Relaunch => RotateCcw,
    Pause => Pause,
    CancelStep => SkipForward,
    Edit => Pencil,
    FollowLive => Radio,
    Stop => CircleStop,
    ToTask => ListPlus,
    AddPoint => StickyNotePlus,
    Settings => Settings,
    Attach => Paperclip,
    Mic => Mic,
    Send => SendHorizontal,
    Play => Play,
    Schedule => CalendarClock,
    // The pages of a project.
    Overview => LayoutDashboard,
    Memory => BookOpen,
    PullRequest => GitPullRequest,
    Plus => Plus,
    Less => Minus,
    Trash => Trash,
    CleanUp => BrushCleaning,
    ChevronDown => ChevronDown,
    ChevronRight => ChevronRight,
    // Things.
    Chat => MessageSquare,
    Agent => Bot,
    Supervised => Users,
    HumanGate => Hand,
    Action => Cog,
    Loop => Repeat,
    FileRead => FileText,
    FileWrite => FilePen,
    FileNew => FilePlus,
    Files => Files,
    Web => Globe,
    Tool => Plug,
    Home => House,
    Worktree => FolderGit2,
    Shield => ShieldCheck,
    Inbox => Inbox,
    Search => Search,
    Workflow => Workflow,
    // Project page.
    Branch => GitBranch,
    Merge => GitMerge,
    Push => CloudUpload,
    FormView => Form,
    Shortcuts => Keyboard,
    MakeDefault => Star,
    YamlView => Code,
    Save => Save,
    Back => ArrowLeft,
    External => ExternalLink,
    OwnWindow => PictureInPicture2,
    MainWindow => AppWindow,
    // Agent and orchestration editors.
    Duplicate => CopyPlus,
    MoveUp => ArrowUp,
    MoveDown => ArrowDown,
    Info => Info,
    // Header navigation (one icon per section).
    NavBoard => List,
    NavThread => MessageCircle,
    NavProjects => FolderTree,
    // Tree of the projects.
    Project => Box,
    FolderAdd => FolderPlus,
    MoveTo => FolderInput,
    More => Ellipsis,
    Ungroup => Ungroup,
    FoldAll => ChevronsDownUp,
    UnfoldAll => ChevronsUpDown,
    Tune => SlidersHorizontal,
    Filter => Funnel,
    OnlyLogbook => ListFilter,
    // Agents column of the thread.
    ViewTree => ListTree,
    PanelFold => PanelLeftClose,
    PanelShow => PanelLeftOpen,
    PanelDetails => PanelRight,
    PaneJoin => ArrowLeftToLine,
    Later => Bookmark,
    Asking => CircleQuestionMark,
    Verified => BadgeCheck,
    Doing => CircleDashed,
    // What a task shows from outside.
    SinceVisit => RotateCcwClock,
    Digest => Newspaper,
    InCircles => RefreshCwOff,
    Points => ListChecks,
    AllSeen => CheckCheck,
    ViewCards => LayoutGrid,
    ViewList => List,
    CopyAsText => ClipboardCopy,
    Language => Languages,
    Offline => CloudOff,
    Pin => Pin,
    Unpin => PinOff,
    Order => ArrowUpDown,
    Reading => FileSearch,
    Command => Terminal,
    // Configuration sub-navigation.
    Folder => Folder,
    NoProject => Minus,
    Machine => Monitor,
    Laptop => Laptop,
    Server => Server,
    Unplug => Unplug,
    Appearance => Palette,
    Phone => Smartphone,
    Wifi => Wifi,
    Clock => Clock,
    Import => Upload,
    Export => Download,
    Update => Download,
    // Diff layouts (review).
    DiffUnified => Rows2,
    DiffSplit => Columns2,
    // Task description.
    Preview => Eye,
    Discard => Undo,
    ImageUpload => ImageUp,
    ImageMissing => ImageOff,
    // Formatting buttons of the Markdown editor.
    FormatHeading => Heading,
    FormatBold => Bold,
    FormatItalic => Italic,
    FormatBullets => List,
    FormatNumbers => ListOrdered,
    FormatTasks => ListTodo,
    FormatQuote => TextQuote,
    FormatCode => Code,
    FormatLink => Link,
    // Concierge (spec §17): its settings page and the Board panel.
    Concierge => ConciergeBell,
    ChevronUp => ChevronUp,
    // Conversation of an agent.
    Pictures => Image,
    Waiting => Clock,
    Width => MoveHorizontal,
    StopTurn => Square,
    Erase => Eraser,
    SignIn => LogIn,
    SignOut => LogOut,
    Spinner => LoaderCircle,
    // Accounts of the harnesses.
    Accounts => CircleUserRound,
    Gauge => Gauge,
    // Reading a document.
    Compare => GitCompare,
    KeepNote => BookmarkPlus,
    Unfold => UnfoldVertical,
    // What only the person can try.
    ToTry => Pointer,
    Wrong => ThumbsDown,
}

/// The app's asset source: the logos of the harnesses and of the
/// sites of tickets, the selected Lucide icons, then the default component icons.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let logo = crate::harness_logo::asset(path).or_else(|| crate::site_logo::asset(path));
        if let Some(bytes) = logo {
            return Ok(Some(bytes.into()));
        }
        // `Assets` answers an error for a path it does not hold: ask the selection first.
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// An icon of `size` pixels. It takes the text color of its parent unless the caller sets one
/// with `.text_color(..)`.
pub fn icon(name: AppIcon, size: f32) -> Icon {
    Icon::new(lucide(name)).size(px(size))
}

/// An icon in a given color token.
pub fn icon_colored(name: AppIcon, size: f32, color: theme::Color) -> Icon {
    icon(name, size).text_color(c(color))
}

/// How an icon button looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconBtnKind {
    /// Grey icon, darker on hover.
    Ghost,
    /// Grey icon that turns red on hover: the action removes or stops something.
    Danger,
}

/// The dark label shown when the pointer rests on an icon button. One line per entry; the
/// first line is the title (600), the others are details.
pub struct TooltipView {
    lines: Vec<SharedString>,
}

/// A tooltip line longer than this (in characters) makes the tooltip wrap at [`TOOLTIP_WIDTH`].
const TOOLTIP_WRAP_AT: usize = 48;
/// Width of a tooltip that wraps. GPUI lays a tooltip out at its min-content size, so a tooltip
/// that may wrap needs a fixed width (else it breaks after every word).
const TOOLTIP_WIDTH: f32 = 320.;

/// The dark label of a tooltip: one line, or a title then its details.
pub fn tooltip_body(lines: &[SharedString]) -> Div {
    let long = lines
        .iter()
        .any(|line| line.chars().count() > TOOLTIP_WRAP_AT);
    let body = div()
        .flex()
        .flex_col()
        .gap_0p5()
        .px(px(8.))
        .py(px(4.))
        .rounded(theme::radius_small())
        .bg(c(theme::INVERSE))
        .text_color(c(theme::ON_INVERSE))
        .font_family(theme::sans())
        .text_size(theme::text_meta())
        .font_weight(FontWeight::MEDIUM)
        .shadow(theme::shadow_floating());
    // Short labels stay on one line; long ones wrap at a fixed width.
    let mut body = if long {
        body.w(px(TOOLTIP_WIDTH))
    } else {
        body.whitespace_nowrap()
    };
    for (i, line) in lines.iter().enumerate() {
        let row = div().child(line.clone());
        body = body.child(if i == 0 && lines.len() > 1 {
            row.font_weight(FontWeight::SEMIBOLD)
        } else if i > 0 {
            row.text_color(c(theme::INVERSE_MUTED))
        } else {
            row
        });
    }
    body
}

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Offset from the pointer, so the label does not sit under it.
        let label = div().pl(px(10.)).pt(px(16.));
        motion::tip(label.child(tooltip_body(&self.lines)))
    }
}

/// Attaches the tooltip `text` to an element.
pub fn with_tooltip(element: Stateful<Div>, text: SharedString) -> Stateful<Div> {
    with_tooltip_lines(element, vec![text])
}

/// Attaches a tooltip of several lines: a title, then details (counters, paths, versions).
pub fn with_tooltip_lines(element: Stateful<Div>, lines: Vec<SharedString>) -> Stateful<Div> {
    if lines.is_empty() {
        return element;
    }
    element.tooltip(move |_, cx| {
        let lines = lines.clone();
        cx.new(|_| TooltipView { lines }).into()
    })
}

fn icon_button_base(
    id: impl Into<ElementId>,
    name: AppIcon,
    lines: Vec<SharedString>,
) -> Stateful<Div> {
    let label = lines.first().cloned().unwrap_or_default();
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(ICON_BUTTON))
        .rounded(theme::radius_small())
        .role(Role::Button)
        .aria_label(label)
        .child(icon(name, ICON));
    // GPUI allows one tooltip per element: the lines are the only tooltip of the button.
    with_tooltip_lines(super::focusable(base), lines)
}

/// A square button that only shows an icon. `label` is its tooltip and its accessible name
/// (always from the i18n catalog). The caller adds `.on_click(..)`.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: AppIcon,
    label: impl Into<SharedString>,
    kind: IconBtnKind,
) -> Stateful<Div> {
    icon_button_lines(id, name, vec![label.into()], kind)
}

/// An [`icon_button`] whose tooltip has several lines: the first is its label and accessible
/// name, the others give details (shortcut, effect).
pub fn icon_button_lines(
    id: impl Into<ElementId>,
    name: AppIcon,
    lines: Vec<SharedString>,
    kind: IconBtnKind,
) -> Stateful<Div> {
    let base = icon_button_base(id, name, lines)
        .text_color(c(theme::TEXT_SUBTLE))
        .cursor_pointer();
    match kind {
        IconBtnKind::Ghost => {
            base.hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT)))
        }
        IconBtnKind::Danger => {
            base.hover(|s| s.bg(c(theme::DANGER_BG)).text_color(c(theme::DANGER)))
        }
    }
}

/// An icon button that cannot be used now; its tooltip says why.
pub fn icon_button_disabled(
    id: impl Into<ElementId>,
    name: AppIcon,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    icon_button_base(id, name, vec![label.into()])
        .text_color(c(theme::BORDER_STRONG))
        .cursor_default()
        .tab_stop(false)
}

/// A round colored badge with an icon (decision kinds, orchestration step kinds).
pub fn icon_badge(name: AppIcon, bg: theme::Color, fg: theme::Color) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_full()
        .bg(c(bg))
        .text_color(c(fg))
        .child(icon(name, ICON))
}

#[cfg(test)]
mod tests {
    use super::{AppAssets, AppIcon, lucide};
    use gpui_kit::AssetSource;

    #[test]
    fn every_icon_is_embedded() {
        for icon in AppIcon::ALL {
            let path = lucide(*icon).path();
            let loaded = AppAssets.load(&path).expect("loads");
            assert!(loaded.is_some(), "{icon:?} ({path}) is not embedded");
        }
    }

    #[test]
    fn the_component_icons_stay_available() {
        // Inputs and other kit components draw their own icons from the default bundle.
        assert!(AppAssets.load("icons/check.svg").unwrap().is_some());
        assert!(!AppAssets.list("icons/").unwrap().is_empty());
    }
}
