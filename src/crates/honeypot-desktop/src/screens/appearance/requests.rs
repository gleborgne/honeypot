//! What the buttons of the Appearance page do: import, export, delete.

use std::path::Path;

use gpui_kit::*;

use crate::app::Shell;
use crate::appearance;
use honeypot_ui::i18n::{tr, trf};
use honeypot_view::appearance::Appearance;
use honeypot_view::theme::Theme;
use honeypot_view::theme_file;
use honeypot_view::theme_library::{ImportError, export_name};

/// Asks for a file. An imported theme is put on at once.
pub(super) fn import(window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr("ui.appearance.import.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |shell, window, cx| {
            import_file(shell, &path, window, cx);
        });
    })
    .detach();
}

fn import_file(shell: &mut Shell, path: &Path, window: &Window, cx: &mut Context<Shell>) {
    let st = &mut shell.appearance;
    match appearance::library(cx).import(path) {
        Ok(theme) => {
            let key = if theme.replaced {
                "ui.appearance.replaced"
            } else {
                "ui.appearance.imported"
            };
            st.said = Some(Ok(trf(key, &[("name", theme.name)])));
            appearance::choose(Appearance::Imported(theme.id), window, cx);
        }
        Err(e) => {
            let why = match e {
                ImportError::Theme(e) => e.message(),
                ImportError::Io(e) => e.to_string(),
            };
            st.said = Some(Err(trf("ui.appearance.refused", &[("why", why)])));
        }
    }
    st.read_again(cx);
    cx.notify();
}

/// Asks where, then writes the whole theme there.
pub(super) fn export(
    name: SharedString,
    theme: &Theme,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let text = theme_file::write(&name, theme);
    // No folder: the system opens the last one used.
    let chosen = cx.prompt_for_new_path(Path::new(""), Some(&export_name(&name)));
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(path))) = chosen.await else {
            return;
        };
        let written = std::fs::write(&path, text);
        let _ = this.update(cx, |shell, cx| {
            shell.appearance.said = Some(match written {
                Ok(()) => Ok(trf(
                    "ui.appearance.exported",
                    &[("path", path.display().to_string())],
                )),
                Err(e) => Err(trf("ui.appearance.not_exported", &[("why", e.to_string())])),
            });
            cx.notify();
        });
    })
    .detach();
}

/// Deletes the theme of the dialog. The app leaves it first when it wears it.
pub(super) fn delete(shell: &mut Shell, window: &Window, cx: &mut Context<Shell>) {
    let Some(deleting) = shell.appearance.deleting.take() else {
        return;
    };
    let deleted = appearance::library(cx).delete(&deleting.id);
    shell.appearance.said = deleted
        .as_ref()
        .err()
        .map(|e| Err(trf("ui.appearance.not_deleted", &[("why", e.to_string())])));
    if deleted.is_ok() && appearance::chosen(cx) == Appearance::Imported(deleting.id) {
        appearance::choose(Appearance::System, window, cx);
    }
    shell.appearance.read_again(cx);
    cx.notify();
}
