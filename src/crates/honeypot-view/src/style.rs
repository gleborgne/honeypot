//! What a view may say about looks without drawing anything: which icon, which kind of button,
//! which color. `honeypot-ui` draws them.

/// A button by its role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    /// Dark (`text`) with a white label: the one main action of a screen or a dialog, and the
    /// user's answer to what waits for them (Approve, Allow, Have the agents fix it). Amber stays
    /// on the "your turn" marks, never on a button.
    Primary,
    /// White with a border.
    Secondary,
    /// White with a red border and text (reject, abort).
    Danger,
    /// No border, for toolbars and "Copy all".
    Ghost,
    /// The main action over strong yellow: dark in both themes, as the yellow does not change.
    HoneyMain,
    /// The other actions there: white in both themes.
    Honey,
}

macro_rules! app_icons {
    ($($variant:ident),* $(,)?) => {
        /// An icon of the app, named by what it means here.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum AppIcon {
    /// A new version of HoneyPot.
    Update,
            $($variant),*
        }

        impl AppIcon {
            /// Every icon, to check that each one is embedded.
            pub const ALL: &'static [AppIcon] = &[$(AppIcon::$variant),*];
        }
    };
}

app_icons! {
    // Decision kinds (inbox).
    Permission,
    Question,
    Plan,
    Diff,
    Failure,
    Proposal,
    // Stall alerts: the stuck-task card and badge, the overdue marker, "dismiss".
    Stuck,
    Overdue,
    DismissAlert,
    // States.
    Check,
    CircleCheck,
    CircleX,
    CircleTodo,
    CircleAlert,
    Kept,
    StateWaitingSlot,
    Quiet,
    Bell,
    Private,
    Longer,
    CodePlace,
    Tests,
    NextBatch,
    InReview,
    // A review by an agent: ask for one, and the page of the roles.
    AskReview,
    Team,
    // Row actions.
    OpenTask,
    Ide,
    Terminal,
    FolderOpen,
    Copy,
    Refresh,
    Close,
    Reopen,
    Snooze,
    WakeUp,
    Archive,
    Rollback,
    Relaunch,
    Pause,
    CancelStep,
    Edit,
    FollowLive,
    Stop,
    ToTask,
    AddPoint,
    Settings,
    Attach,
    Mic,
    Send,
    Play,
    Schedule,
    // The pages of a project.
    Overview,
    Memory,
    PullRequest,
    Plus,
    Less,
    Trash,
    CleanUp,
    ChevronDown,
    ChevronRight,
    // Things.
    Chat,
    Agent,
    Supervised,
    HumanGate,
    Action,
    Loop,
    FileRead,
    FileWrite,
    FileNew,
    Files,
    Web,
    Tool,
    Home,
    Worktree,
    Shield,
    Inbox,
    Search,
    Workflow,
    // Project page.
    Branch,
    Merge,
    Push,
    FormView,
    Shortcuts,
    MakeDefault,
    YamlView,
    Save,
    Back,
    External,
    OwnWindow,
    MainWindow,
    // Agent and orchestration editors.
    Duplicate,
    MoveUp,
    MoveDown,
    Info,
    // Header navigation (one icon per section).
    NavBoard,
    NavThread,
    NavProjects,
    Project,
    FolderAdd,
    MoveTo,
    More,
    Ungroup,
    FoldAll,
    UnfoldAll,
    Tune,
    Filter,
    OnlyLogbook,
    // Agents column of the thread.
    ViewTree,
    PanelFold,
    PanelShow,
    PanelDetails,
    PaneJoin,
    Later,
    Asking,
    Verified,
    Doing,
    // What a task shows from outside.
    SinceVisit,
    Digest,
    InCircles,
    Points,
    AllSeen,
    ViewCards,
    ViewList,
    // The description of a pull request.
    CopyAsText,
    Language,
    Offline,
    Pin,
    Unpin,
    Order,
    Reading,
    Command,
    // Configuration sub-navigation.
    Folder,
    NoProject,
    Machine,
    // The machines: this one, another, one that does not answer.
    Laptop,
    Server,
    Unplug,
    Appearance,
    // Settings › Phones.
    Phone,
    Wifi,
    Clock,
    Import,
    Export,
    // Diff layouts (review).
    DiffUnified,
    DiffSplit,
    // Task description.
    Preview,
    Discard,
    ImageUpload,
    ImageMissing,
    // Formatting buttons of the Markdown editor.
    FormatHeading,
    FormatBold,
    FormatItalic,
    FormatBullets,
    FormatNumbers,
    FormatTasks,
    FormatQuote,
    FormatCode,
    FormatLink,
    // Concierge (spec §17): its settings page and the Board panel.
    Concierge,
    ChevronUp,
    // The conversation of an agent.
    Pictures,
    Waiting,
    Width,
    StopTurn,
    // Empties the screen of a terminal.
    Erase,
    SignIn,
    SignOut,
    Spinner,
    // The accounts and what is left of them.
    Accounts,
    Gauge,
    // Reading a document.
    Compare,
    KeepNote,
    Unfold,
    ToTry,
    Wrong,
}
