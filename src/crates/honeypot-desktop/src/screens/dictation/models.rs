//! The list of the models: the ones to download, then the one of the person.

use super::*;
use honeypot_dictation::Model;
use honeypot_view::viewmodel::TagKind;

pub(super) fn section(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut rows = card();
    for (at, model) in KNOWN.iter().enumerate() {
        rows = rows.child(apart(row(shell, at, model, cx), at));
    }
    if let Some(folder) = prefs::dictation().folder {
        rows = rows.child(apart(own_row(shell, folder, cx), KNOWN.len()));
    }
    let st = &shell.dictation_page;
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_label(tr("ui.dictation.models")))
        .child(rows)
        .child(muted(tr("ui.dictation.own.about")))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    button_with_icon(
                        "dictation-pick-folder",
                        AppIcon::FolderOpen,
                        tr("ui.dictation.own.folder"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|_, _, window, cx| library::pick(false, window, cx))),
                )
                .child(
                    button_with_icon(
                        "dictation-pick-file",
                        AppIcon::Attach,
                        tr("ui.dictation.own.file"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|_, _, window, cx| library::pick(true, window, cx))),
                ),
        )
        .children(st.refused.as_ref().map(|path| {
            danger(trf(
                "ui.dictation.own.refused",
                &[("path", path.display().to_string())],
            ))
        }))
}

/// The catalogs add the unit.
fn megabytes(bytes: u64) -> String {
    bytes.div_ceil(1_000_000).to_string()
}

fn apart(row: Div, at: usize) -> Div {
    if at > 0 {
        row.border_t_1().border_color(c(theme::BORDER))
    } else {
        row
    }
}

fn row(shell: &Shell, at: usize, model: &'static Model, cx: &mut Context<Shell>) -> Div {
    let st = &shell.dictation_page;
    let id = model.id;
    let state = st.models.get(at).copied().unwrap_or_default();
    let download = st.download.as_ref().filter(|d| d.model == id);
    let in_use = st.in_use == Some(InUse::Known(model));
    let failed = st.failed.as_ref().filter(|(of, ..)| *of == id);
    let name = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(model.name))
        .children((at == 0).then(|| tag(tr("ui.dictation.recommended"), TagKind::Info)))
        .children(in_use.then(|| tag(tr("ui.dictation.in_use"), TagKind::Ok)));
    let facts = trf(
        "ui.dictation.facts",
        &[
            ("size", megabytes(model.size())),
            ("licence", model.licence.to_owned()),
        ],
    );
    let page = icon_button(
        SharedString::from(format!("{id}-page")),
        AppIcon::External,
        tr("ui.dictation.page"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        if !crate::quiet::skips_opening(model.page)
            && let Err(why) = crate::opener::open_url(model.page)
        {
            shell.store.error = Some(why.into());
        }
        cx.notify();
    }));
    let about = words()
        .child(name)
        .child(muted(tr(model.about)))
        .child(muted(facts).text_size(theme::text_meta()));
    let mut actions = div().flex().flex_none().items_center().gap_1p5();
    if download.is_some() {
        actions = actions.child(
            button(
                SharedString::from(format!("{id}-cancel")),
                tr("ui.dictation.cancel"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|shell, _, _, cx| {
                library::cancel(shell);
                cx.notify();
            })),
        );
    } else {
        actions = actions
            .children(main_action(
                shell,
                model,
                state,
                in_use,
                failed.is_some(),
                cx,
            ))
            .children((state != OnDisk::Nothing).then(|| {
                icon_button(
                    SharedString::from(format!("{id}-delete")),
                    AppIcon::Trash,
                    tr("ui.dictation.delete"),
                    IconBtnKind::Danger,
                )
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.dictation_page.deleting = Some(id);
                    cx.notify();
                }))
            }));
    }
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(about)
        .child(actions.child(page));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3()
        .child(head)
        .children(download.map(|download| progress(download.done, model.size())))
        .children(failed.map(|(_, problem, detail)| failure(id, *problem, detail)))
        .children((st.deleting == Some(id)).then(|| confirm(model, cx)))
}

/// What to do with a model: use it, or get it.
fn main_action(
    shell: &Shell,
    model: &'static Model,
    state: OnDisk,
    in_use: bool,
    failed: bool,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let id = model.id;
    if state == OnDisk::Whole {
        return (!in_use).then(|| {
            button(
                SharedString::from(format!("{id}-use")),
                tr("ui.dictation.use"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                library::use_known(shell, id);
                cx.notify();
            }))
        });
    }
    let key = match (failed, state) {
        (true, _) => "ui.dictation.retry",
        (false, OnDisk::Part) => "ui.dictation.resume",
        (false, _) => "ui.dictation.download",
    };
    // The first model is the one to take when there is none yet.
    let first = shell.dictation_page.in_use.is_none() && *model == KNOWN[0];
    let get = button_with_icon(
        SharedString::from(format!("{id}-download")),
        AppIcon::Export,
        tr(key),
        if first {
            BtnKind::Primary
        } else {
            BtnKind::Secondary
        },
    );
    Some(if library::downloading(shell).is_some() {
        // One at a time.
        disabled(get)
    } else {
        get.on_click(
            cx.listener(move |shell, _, window, cx| library::download(shell, model, window, cx)),
        )
    })
}

fn progress(done: u64, total: u64) -> Div {
    let text = trf(
        "ui.dictation.progress",
        &[("done", megabytes(done)), ("total", megabytes(total))],
    );
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(progress_bar(
            done as f32 / total.max(1) as f32,
            theme::SUCCESS,
        ))
        .child(muted(text))
}

fn failure(id: &'static str, problem: Problem, detail: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(danger(tr(problem_key(problem))))
        .children((!detail.is_empty()).then(|| {
            selectable(format!("{id}-detail"), detail.to_owned())
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
        }))
}

fn confirm(model: &'static Model, cx: &mut Context<Shell>) -> Div {
    let id = model.id;
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w(px(200.)).child(trf(
            "ui.dictation.delete.ask",
            &[("name", model.name.to_owned())],
        )))
        .child(
            button(
                "dictation-keep",
                tr("ui.dictation.keep"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.dictation_page.deleting = None;
                cx.notify();
            })),
        )
        .child(
            button(
                "dictation-delete",
                tr("ui.dictation.delete"),
                BtnKind::Danger,
            )
            .on_click(
                cx.listener(move |shell, _, window, cx| library::delete(shell, id, window, cx)),
            ),
        )
}

fn own_row(shell: &Shell, folder: PathBuf, cx: &mut Context<Shell>) -> Div {
    let in_use = shell.dictation_page.in_use == Some(InUse::Own(folder.clone()));
    let name = folder
        .file_name()
        .unwrap_or(folder.as_os_str())
        .to_string_lossy()
        .into_owned();
    let about = words()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                .children(in_use.then(|| tag(tr("ui.dictation.in_use"), TagKind::Ok))),
        )
        .child(muted(tr("ui.dictation.own.yours")))
        .child(muted(folder.display().to_string()).text_size(theme::text_meta()));
    let usable = (!in_use).then(|| {
        button("own-use", tr("ui.dictation.use"), BtnKind::Secondary).on_click(cx.listener(
            move |shell, _, _, cx| {
                if model_files(&folder).is_some() {
                    library::use_own(shell, folder.clone());
                } else {
                    shell.dictation_page.refused = Some(folder.clone());
                }
                cx.notify();
            },
        ))
    });
    let forget = icon_button(
        "own-forget",
        AppIcon::Close,
        tr("ui.dictation.own.forget"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        library::forget_own(shell);
        cx.notify();
    }));
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .child(about)
        .children(usable)
        .child(forget)
}

/// The words of a row; the buttons go under them in a narrow window.
fn words() -> Div {
    div().flex().flex_col().flex_1().min_w(px(260.)).gap_0p5()
}
