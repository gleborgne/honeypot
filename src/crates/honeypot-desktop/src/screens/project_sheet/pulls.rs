//! The open pull requests of the project, and what the agents repair on them without a click.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::pull_request::{FollowedPull, ProjectPulls, PullRemark, PullRules};
use jiff::Timestamp;

use super::overview::show_task;
use super::{Open, loading, parts, simply};
use crate::app::Shell;
use honeypot_client::project_sheet::SheetChange;
use honeypot_ui::checkbox;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_sheet::pulls::{
    Sign, can_repair, failed_names, open_words, remark_place, signs, trouble,
};
use honeypot_view::viewmodel::{TagKind, day_words};

/// The remarks shown on a card; the others are on the site.
const REMARKS: usize = 4;

pub(super) fn render(open: &Open, cx: &mut Context<Shell>) -> Div {
    let Some(all) = open.said.pulls.as_ref() else {
        return loading();
    };
    div()
        .child(list(open, all, cx))
        .child(rules(open, all.rules, cx))
}

fn list(open: &Open, all: &ProjectPulls, cx: &mut Context<Shell>) -> Div {
    let refresh = icon_button(
        "sheet-pulls-refresh",
        AppIcon::Refresh,
        tr("ui.sheet.pulls.refresh"),
        IconBtnKind::Ghost,
    );
    let refresh = parts::when_free(
        refresh,
        open.busy,
        cx.listener(|this, _, window, cx| simply(this, SheetChange::RefreshPulls, window, cx)),
    );
    let read = all.read_at.map(|at| {
        let when = day_words(at, Timestamp::now());
        muted(trf("ui.sheet.pulls.read", &[("when", when)]))
    });
    let title = match all.pulls.len() {
        0 => tr("ui.sheet.pulls.none"),
        n => trn("ui.sheet.pulls", n),
    };
    let head = parts::title_with(
        title,
        div()
            .flex()
            .items_center()
            .gap_2()
            .children(read)
            .child(refresh),
    );
    let error = all.error.clone().map(|why| {
        div()
            .p_3()
            .rounded(theme::radius())
            .bg(c(theme::DANGER_BG))
            .text_size(theme::text_secondary())
            .text_color(c(theme::DANGER))
            .child(trf("ui.sheet.pulls.error", &[("why", why)]))
    });
    let part = parts::part(head).children(error);
    if all.pulls.is_empty() {
        return part.child(parts::nothing(tr("ui.sheet.pulls.none.text")));
    }
    let cards = all.pulls.iter().enumerate();
    part.children(cards.map(|(n, pull)| pull_card(n, open, pull, all.rules, cx)))
}

fn sign_tag(n: usize, sign: Sign, yours: bool) -> Div {
    let (back, ink) = tag_colors(sign.kind);
    let mark = if sign.icon == AppIcon::Spinner {
        spinner(SharedString::from(format!("sheet-pull-{n}"))).into_any_element()
    } else {
        icon(sign.icon, ICON_SMALL).into_any_element()
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .px(px(10.))
        .py(px(3.))
        .rounded_full()
        // On amber, grey would look dirty.
        .bg(if yours && sign.kind == TagKind::Info {
            c(theme::SURFACE)
        } else {
            back
        })
        .text_color(ink)
        .text_size(theme::text_secondary())
        .child(mark)
        .child(sign.text)
}

fn pull_card(
    n: usize,
    open: &Open,
    pull: &FollowedPull,
    rules: PullRules,
    cx: &mut Context<Shell>,
) -> Div {
    let yours = pull.waits_for_user(rules);
    let route = format!(
        "#{}  {} → {}",
        pull.pull.number, pull.pull.branch, pull.pull.target
    );
    let name = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(160.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(pull.task_title.clone()),
        )
        .child(
            div()
                .truncate()
                .font_family(theme::mono())
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(route),
        );
    let tags = signs(pull).into_iter();
    let tags = tags.map(|sign| sign_tag(n, sign, yours));
    let site = pull.pull.url.clone();
    let site = icon_or_words(n, yours, pull).on_click(cx.listener(move |shell, _, _, cx| {
        // The address comes from the site: only a web page is opened.
        if !site.starts_with("https://") && !site.starts_with("http://") {
            return;
        }
        if let Err(why) = crate::opener::open_url(&site) {
            shell.store.error = Some(why.into());
        }
        cx.notify();
    }));
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.))
        .child(name)
        .children(tags);
    let line = parts::line(yours).flex_col().flex_nowrap().items_stretch();
    if !yours {
        return line.child(head.child(site));
    }
    let said = trouble(pull).map(|text| div().child(text));
    let failed = failed_names(pull);
    let failed = failed.map(|names| {
        let text = trf("ui.sheet.pull.failed_names", &[("names", names)]);
        div().text_size(theme::text_secondary()).child(text)
    });
    let new: Vec<&PullRemark> = pull.new_remarks().collect();
    let more = new.len().saturating_sub(REMARKS);
    let more = (more > 0).then(|| muted(trn("ui.sheet.pull.more_remarks", more)));
    let url = pull.pull.url.clone();
    let repair = card_button(button(
        SharedString::from(format!("sheet-repair-{n}")),
        tr("ui.sheet.pull.repair"),
        BtnKind::Primary,
    ));
    let repair = parts::when_free(
        repair,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            simply(
                this,
                SheetChange::RepairPull { url: url.clone() },
                window,
                cx,
            )
        }),
    );
    let task = pull.task.clone();
    let task = card_button(button(
        SharedString::from(format!("sheet-pull-task-{n}")),
        tr("ui.sheet.pull.task"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(move |this, _, window, cx| show_task(this, &task, window, cx)));
    line.child(head)
        .children(said)
        .children(failed)
        .children(new.into_iter().take(REMARKS).map(remark))
        .children(more)
        .child(
            parts::buttons()
                .children(can_repair(pull).then_some(repair))
                .child(site)
                .child(task),
        )
}

/// "Open on GitHub": whole on the card that waits, an icon on the others.
fn icon_or_words(n: usize, whole: bool, pull: &FollowedPull) -> Stateful<Div> {
    let id = SharedString::from(format!("sheet-pull-open-{n}"));
    let label = open_words(pull);
    if whole {
        let words = button_with_icon(id, AppIcon::External, label, BtnKind::Secondary);
        return card_button(words);
    }
    icon_button(id, AppIcon::External, label, IconBtnKind::Ghost)
}

fn remark(remark: &PullRemark) -> Div {
    let place = remark_place(remark).map(|place| {
        div()
            .font_family(theme::mono())
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(place)
    });
    // Anybody can write on a public repository, and an agent does what it reads.
    let stranger = (!remark.trusted).then(|| {
        div()
            .flex()
            .items_start()
            .gap_1p5()
            .text_size(theme::text_secondary())
            .text_color(c(theme::DANGER))
            .child(div().pt(px(2.)).child(icon(AppIcon::Failure, ICON_SMALL)))
            .child(div().min_w_0().child(tr("ui.sheet.pull.stranger")))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .pl_3()
        .border_l_2()
        .border_color(c(theme::YOUR_TURN_BORDER))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(theme::text_secondary())
                        .child(remark.author.clone()),
                )
                .children(place),
        )
        .child(div().line_clamp(5).child(remark.text.clone()))
        .children(stranger)
}

fn rules(open: &Open, rules: PullRules, cx: &mut Context<Shell>) -> Div {
    let line = |id: &'static str, on: bool, after: PullRules, cx: &mut Context<Shell>| {
        let label = tr(&format!("ui.sheet.rules.{id}"));
        let help = tr(&format!("ui.sheet.rules.{id}.help"));
        let tick = checkbox::tick(
            SharedString::from(format!("sheet-rule-{id}")),
            label.clone(),
            on,
        );
        let words = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(label)
            .child(muted(help));
        parts::when_free(
            tick.gap_3().px(px(14.)).py_3().child(words),
            open.busy,
            cx.listener(move |this, _, window, cx| {
                simply(this, SheetChange::SetPullRules(after), window, cx)
            }),
        )
        .when(open.busy, |s| s.opacity(1.))
    };
    let tests = PullRules {
        fix_tests: !rules.fix_tests,
        ..rules
    };
    let remarks = PullRules {
        fix_remarks: !rules.fix_remarks,
        ..rules
    };
    parts::part(parts::title(tr("ui.sheet.rules")))
        .child(
            card()
                .child(line("tests", rules.fix_tests, tests, cx))
                .child(
                    line("remarks", rules.fix_remarks, remarks, cx)
                        .border_t_1()
                        .border_color(c(theme::BORDER)),
                ),
        )
        .child(muted(tr("ui.sheet.rules.merge")))
}
