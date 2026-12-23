//! Step 2 of the first run: creating or choosing the root folder.

use gpui_kit::component::input::Input;
use gpui_kit::*;

use super::{Step, error_line, page, scroll, stepper};
use crate::app::{Route, Shell};
use crate::service_process::{self};
use crate::setup::{self, SetupError};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

/// Which card a path goes to.
#[derive(Clone, Copy)]
enum Target {
    New,
    Existing,
}

/// The root folder is set: save it and start the service. In mock mode nothing is written.
fn use_root(shell: &mut Shell, target: Target, window: &mut Window, cx: &mut Context<Shell>) {
    let input = match target {
        Target::New => &shell.startup.new_path,
        Target::Existing => &shell.startup.existing_path,
    };
    let text = input.read(cx).value().to_string();
    let live = shell.service.is_live();
    // Checks only read the disk: the mock runs them too.
    let result = match target {
        Target::New if !live => Ok(None),
        Target::New => setup::create(&text).map(Some),
        Target::Existing => setup::check_existing(&text).map(|root| live.then_some(root)),
    }
    .map(|root| root.unwrap_or_default());
    let result = result.and_then(|root| {
        if !live {
            return Ok(());
        }
        match service_process::data_layout() {
            Some(layout) => setup::save_root(&layout, &root),
            None => Err(SetupError::Io(tr("ui.onboarding.error.no_data_dir").into())),
        }
    });
    let st = &mut shell.startup;
    match result {
        Ok(()) => {
            st.new_error = None;
            st.existing_error = None;
            st.choosing = false;
            st.ready = true;
            st.step = Step::Project;
            shell.service.start();
            shell.go(Route::Board, window, cx);
        }
        Err(e) => {
            let message = Some(e.message());
            match target {
                Target::New => st.new_error = message,
                Target::Existing => st.existing_error = message,
            }
        }
    }
    cx.notify();
}

/// The system folder picker; the chosen folder fills the input of `target`.
fn browse(target: Target, window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("ui.onboarding.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |shell, window, cx| {
            let (input, path) = match target {
                Target::New => (&shell.startup.new_path, setup::new_root_in(&path)),
                Target::Existing => (&shell.startup.existing_path, path),
            };
            let text = path.display().to_string();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
            cx.notify();
        });
    })
    .detach();
}

// ---------------------------------------------------------------- step 2: root folder

/// One of the two choices: a title, a line of help, the path, Browse and the main button.
fn choice_card(shell: &Shell, target: Target, cx: &mut Context<Shell>) -> Div {
    let (id, title, help, action, input, error, kind) = match target {
        Target::New => (
            "new",
            "ui.onboarding.create.title",
            "ui.onboarding.create.help",
            "ui.onboarding.create.action",
            &shell.startup.new_path,
            &shell.startup.new_error,
            BtnKind::Primary,
        ),
        Target::Existing => (
            "existing",
            "ui.onboarding.existing.title",
            "ui.onboarding.existing.help",
            "ui.onboarding.existing.action",
            &shell.startup.existing_path,
            &shell.startup.existing_error,
            BtnKind::Secondary,
        ),
    };
    let mut card = card()
        .p_5()
        .gap_3()
        .child(
            div()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(title)),
        )
        .child(muted(tr(help)))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .font_family(theme::mono())
                        .child(Input::new(input)),
                )
                .child(
                    button(
                        SharedString::from(format!("onboarding-browse-{id}")),
                        tr("ui.onboarding.browse"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(move |_, _, window, cx| browse(target, window, cx))),
                ),
        );
    if let Some(error) = error {
        card = card.child(error_line(error));
    }
    card.child(
        div().flex().child(
            button(
                SharedString::from(format!("onboarding-go-{id}")),
                tr(action),
                kind,
            )
            .on_click(cx.listener(move |shell, _, window, cx| use_root(shell, target, window, cx))),
        ),
    )
}

pub(super) fn welcome(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let mut page = page();
    // From a failed start, the root folder is chosen again: not a first run.
    if !shell.startup.choosing {
        page = page.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(stepper(Step::Root))
                .child(
                    button_with_icon(
                        "onboarding-back",
                        AppIcon::Back,
                        tr("ui.onboarding.back"),
                        BtnKind::Ghost,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.startup.step = Step::Tools;
                        cx.notify();
                    })),
                ),
        );
    }
    let page = page
        .child(page_title(tr("ui.onboarding.root.title")))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr("ui.onboarding.intro1"))
                .child(tr("ui.onboarding.intro2")),
        )
        .child(choice_card(shell, Target::New, cx))
        .child(choice_card(shell, Target::Existing, cx));
    scroll("onboarding", page)
}
