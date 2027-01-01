//! The form of a task that comes back: what to do, who does it and when.

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::repeat::{Repeat, RepeatDraft, RepeatTime, Rhythm};

use super::{Open, change, parts};
use crate::app::Shell;
use crate::dictation;
use crate::screens::pickers::{self, Place, launcher_picker};
use crate::screens::project_form::{labelled, set_text, text_input};
use honeypot_client::project_sheet::SheetChange;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_sheet::rhythm::{Every, day_name, read_clock, write_clock};

pub(super) struct RepeatForm {
    /// The one being changed. `None`: a new one.
    id: Option<String>,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    launcher: Option<String>,
    every: Every,
    week_day: i8,
    month_day: Entity<InputState>,
    clock: Entity<InputState>,
    before: Typed,
}

/// What the form holds, to know whether something changed.
#[derive(Debug, Clone, PartialEq)]
struct Typed {
    draft: RepeatDraft,
    clock: String,
    month_day: String,
}

impl RepeatForm {
    pub(super) fn is_new(&self) -> bool {
        self.id.is_none()
    }

    pub(super) fn is_of(&self, id: &str) -> bool {
        self.id.as_deref() == Some(id)
    }

    pub(super) fn changed(&self, cx: &App) -> bool {
        self.typed(cx) != self.before
    }

    fn date(&self, cx: &App) -> Option<i8> {
        let typed = self.month_day.read(cx).value();
        let day = typed.trim().parse().ok()?;
        (1..=31).contains(&day).then_some(day)
    }

    fn typed(&self, cx: &App) -> Typed {
        let clock = self.clock.read(cx).value().to_string();
        let month_day = self.month_day.read(cx).value().to_string();
        let (hour, minute) = read_clock(&clock).unwrap_or_default();
        let rhythm = self.every.rhythm(self.week_day, self.date(cx).unwrap_or(1));
        Typed {
            draft: RepeatDraft {
                title: self.title.read(cx).value().trim().to_owned(),
                description: self.description.read(cx).value().trim().to_owned(),
                success_criteria: self.before.draft.success_criteria.clone(),
                orchestration: self.launcher.clone().unwrap_or_default(),
                time: RepeatTime {
                    rhythm,
                    hour,
                    minute,
                },
            },
            clock,
            month_day,
        }
    }

    fn good_clock(&self, cx: &App) -> bool {
        read_clock(&self.clock.read(cx).value()).is_some()
    }

    fn good_date(&self, cx: &App) -> bool {
        self.every != Every::Month || self.date(cx).is_some()
    }

    /// The draft, when nothing is missing.
    fn ready(&self, cx: &App) -> Option<RepeatDraft> {
        let draft = self.typed(cx).draft;
        let whole = !draft.title.is_empty() && !draft.orchestration.is_empty();
        (whole && self.good_clock(cx) && self.good_date(cx)).then_some(draft)
    }
}

/// Opens the form, on `repeat` or on a new one.
pub(super) fn start(
    shell: &mut Shell,
    repeat: Option<&Repeat>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(project) = shell.sheets.open.as_ref().map(|open| open.project.clone()) else {
        return;
    };
    let draft = match repeat {
        Some(repeat) => repeat.draft.clone(),
        None => RepeatDraft {
            title: String::new(),
            description: String::new(),
            success_criteria: Vec::new(),
            orchestration: pickers::chosen(&shell.store, &[project], None).unwrap_or_default(),
            time: RepeatTime {
                rhythm: Rhythm::Week { day: 1 },
                hour: 9,
                minute: 0,
            },
        },
    };
    let (week_day, date) = match draft.time.rhythm {
        Rhythm::Week { day } => (day, 1),
        Rhythm::Month { day } => (1, day),
        Rhythm::Day | Rhythm::Weekday => (1, 1),
    };
    let title = text_input(tr("ui.sheet.repeat.name.hint"), window, cx);
    set_text(&title, draft.title.clone(), window, cx);
    let clock = text_input("09:00".into(), window, cx);
    let hour = write_clock(draft.time.hour, draft.time.minute);
    set_text(&clock, hour.clone(), window, cx);
    let month_day = text_input("1".into(), window, cx);
    set_text(&month_day, date.to_string(), window, cx);
    let words = draft.description.clone();
    let description = cx.new(|cx| {
        let mut input = TextareaState::new(window, cx)
            .auto_grow(3, 8)
            .placeholder(tr("ui.sheet.repeat.what.hint"));
        input.set_value(words, window, cx);
        input
    });
    cx.subscribe_in(
        &description,
        window,
        |_: &mut Shell, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        },
    )
    .detach();
    title.update(cx, |input, cx| input.focus(window, cx));
    let mut form = RepeatForm {
        id: repeat.map(|repeat| repeat.id.clone()),
        title,
        description,
        launcher: Some(draft.orchestration.clone()).filter(|id| !id.is_empty()),
        every: Every::of(draft.time.rhythm),
        week_day,
        month_day,
        clock,
        before: Typed {
            draft,
            clock: hour,
            month_day: date.to_string(),
        },
    };
    form.before = form.typed(cx);
    if let Some(open) = shell.sheets.open.as_mut() {
        open.form = Some(form);
    }
    cx.notify();
}

fn with_form(shell: &mut Shell, cx: &mut Context<Shell>, work: impl FnOnce(&mut RepeatForm)) {
    if let Some(form) = shell.sheets.open.as_mut().and_then(|o| o.form.as_mut()) {
        work(form);
    }
    cx.notify();
}

/// Who does the work, picked in the menu.
pub fn pick_launcher(shell: &mut Shell, id: String, _: &mut Window, cx: &mut Context<Shell>) {
    with_form(shell, cx, |form| form.launcher = Some(id));
}

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(form) = shell.sheets.open.as_ref().and_then(|o| o.form.as_ref()) else {
        return;
    };
    let Some(draft) = form.ready(cx) else {
        return;
    };
    let what = match form.id.clone() {
        Some(id) => SheetChange::EditRepeat { id, draft },
        None => SheetChange::AddRepeat(draft),
    };
    let sent = form.title.entity_id();
    // Another form may be open by now: it stays.
    change(shell, what, window, cx, move |shell, _, _, cx| {
        if let Some(open) = shell.sheets.open.as_mut() {
            open.form.take_if(|form| form.title.entity_id() == sent);
        }
        cx.notify();
    });
}

pub(super) fn render(
    shell: &Shell,
    open: &Open,
    form: &RepeatForm,
    cx: &mut Context<Shell>,
) -> Div {
    let title = match &form.id {
        Some(_) => trf(
            "ui.sheet.repeat.edit_title",
            &[("name", form.before.draft.title.clone())],
        ),
        None => tr("ui.sheet.repeat.new_title"),
    };
    let name = tr("ui.sheet.repeat.name");
    let what = tr("ui.sheet.repeat.what");
    let projects = [open.project.clone()];
    let who = launcher_picker(
        shell,
        Place::Repeat,
        &projects,
        form.launcher.as_deref(),
        pick_launcher,
        cx,
    );
    let mut rhythms = div().flex().flex_wrap().gap_2();
    for every in Every::ALL {
        let id = SharedString::from(format!("sheet-every-{every:?}"));
        rhythms = rhythms.child(choice(id, every.label(), form.every == every).on_click(
            cx.listener(move |this, _, _, cx| with_form(this, cx, |form| form.every = every)),
        ));
    }
    let day = match form.every {
        Every::Week => {
            let mut days = div().flex().flex_wrap().gap_2();
            for day in 1..=7 {
                let id = SharedString::from(format!("sheet-day-{day}"));
                days = days.child(choice(id, day_name(day), form.week_day == day).on_click(
                    cx.listener(move |this, _, _, cx| {
                        with_form(this, cx, |form| form.week_day = day)
                    }),
                ));
            }
            Some(labelled(tr("ui.sheet.repeat.on"), None, days, vec![]))
        }
        Every::Month => {
            let label = tr("ui.sheet.repeat.on_date");
            let wrong = (!form.good_date(cx)).then(|| tr("ui.sheet.repeat.bad_date"));
            let field = Input::new(&form.month_day).aria_label(label.clone());
            let field = div().w(px(90.)).child(field);
            Some(labelled(label, None, field, wrong.into_iter().collect()))
        }
        Every::Day | Every::Weekday => None,
    };
    let hour = tr("ui.sheet.repeat.at");
    let wrong = (!form.good_clock(cx)).then(|| tr("ui.sheet.repeat.bad_time"));
    let clock = Input::new(&form.clock).aria_label(hour.clone());
    let clock = div().w(px(90.)).child(clock);
    let cancel = button(
        "sheet-repeat-cancel",
        tr("ui.sheet.cancel"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        if let Some(open) = this.sheets.open.as_mut() {
            open.form = None;
        }
        cx.notify();
    }));
    let go = button("sheet-repeat-save", tr("ui.sheet.save"), BtnKind::Primary);
    let go = parts::when_free(
        go,
        open.busy || form.ready(cx).is_none(),
        cx.listener(|this, _, window, cx| save(this, window, cx)),
    );
    let description = Textarea::new(&form.description).aria_label(what.clone());
    card()
        .gap_4()
        .p_4()
        .border_color(c(theme::BORDER_STRONG))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(labelled(
            name.clone(),
            None,
            Input::new(&form.title).aria_label(name),
            vec![],
        ))
        .child(labelled(
            what,
            None,
            dictation::beside(&form.description, description, cx),
            vec![],
        ))
        .child(labelled(
            tr("ui.sheet.repeat.who"),
            None,
            div().flex().child(who),
            vec![],
        ))
        .child(labelled(tr("ui.sheet.repeat.when"), None, rhythms, vec![]))
        .children(day)
        .child(labelled(hour, None, clock, wrong.into_iter().collect()))
        .child(div().flex().justify_end().gap_2().child(cancel).child(go))
}
