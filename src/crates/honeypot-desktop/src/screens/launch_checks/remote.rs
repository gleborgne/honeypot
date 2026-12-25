//! Before a launch on another machine: what is ready there, the commit the agent starts from, and
//! what stays on this computer (only commits travel).

use super::*;
use honeypot_view::board::launcher_name;
use honeypot_view::machines;

/// `None` for a launch on this computer.
pub(super) fn before(shell: &Shell, subject: &Subject, preview: &LaunchPreview) -> Option<Div> {
    let away = shell.store.machine(subject.machine.as_ref()?)?;
    let name = away.name().to_owned();
    let projects = subject.question.projects.iter().map(|id| {
        let project = away.side.project_name(id);
        let text = trf("ui.machines.before.project", &[("project", project)]);
        line(AppIcon::Check, theme::SUCCESS, text)
    });
    let agent = launcher_name(&subject.question.orchestration);
    let ready = machines::ready_line(agent, machines::places(&away.side.counters));
    let starts = machines::start_lines(&name, &preview.repos);
    let starts = starts
        .into_iter()
        .map(|text| line(AppIcon::Branch, theme::TEXT_SUBTLE, text.into()));
    let help = trf("ui.machines.before.stays_help", &[("name", name.clone())]);
    let stays = div()
        .flex()
        .flex_col()
        .child(line(
            AppIcon::FileRead,
            theme::TEXT_SUBTLE,
            tr("ui.machines.before.stays"),
        ))
        .child(muted(help).pl(px(ICON_SMALL + 8.)));
    let title = trf("ui.machines.before.title", &[("name", name)]);
    Some(
        boxed()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(projects)
            .child(line(AppIcon::Check, theme::SUCCESS, ready.into()))
            .children(starts)
            .child(stays),
    )
}
