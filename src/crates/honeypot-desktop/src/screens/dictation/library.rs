//! What the page does: reads the disk and the microphones, downloads and deletes models, takes a
//! model of the person.

use std::path::Path;
use std::time::Duration;

use super::*;
use honeypot_dictation::{Event, ListenerSpec, Model, installed};

/// Reads the disk again.
pub(super) fn refresh(shell: &mut Shell) {
    let Some(folder) = dictation::models_folder() else {
        return;
    };
    let st = &mut shell.dictation_page;
    st.models = KNOWN.iter().map(|model| on_disk(model, &folder)).collect();
    st.in_use = prefs::dictation().in_use(&folder);
}

fn on_disk(model: &Model, models: &Path) -> OnDisk {
    let folder = models.join(model.id);
    if installed(model, &folder) {
        OnDisk::Whole
    } else if folder.is_dir() {
        OnDisk::Part
    } else {
        OnDisk::Nothing
    }
}

pub(super) fn read_microphones(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let (listener, mut events) = Listener::start(&dictation::program(), &ListenerSpec::Devices);
    shell.dictation_page.asking = Some(listener);
    cx.spawn_in(window, async move |this, cx| {
        while let Some(event) = events.recv().await {
            let read = this.update(cx, |shell, cx| {
                let st = &mut shell.dictation_page;
                match event {
                    Event::Devices { devices } => {
                        st.microphones = Some(devices);
                        st.no_microphones = None;
                    }
                    Event::Error { problem, .. } => st.no_microphones = Some(problem),
                    _ => {}
                }
                cx.notify();
            });
            if read.is_err() {
                break;
            }
        }
    })
    .detach();
}

pub(super) fn download(
    shell: &mut Shell,
    model: &'static Model,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(models) = dictation::models_folder() else {
        return;
    };
    let spec = ListenerSpec::Download {
        model: model.id.to_owned(),
        to: models.join(model.id),
    };
    let (program, mut events) = Listener::start(&dictation::program(), &spec);
    let st = &mut shell.dictation_page;
    st.failed = None;
    st.deleting = None;
    st.download = Some(Download {
        model: model.id,
        done: 0,
        _program: Some(program),
    });
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        while let Some(event) = events.recv().await {
            let told = this.update(cx, |shell, cx| {
                // Cancelled: what it still says is about nothing.
                if downloading(shell) == Some(model.id) {
                    follow(shell, model, event);
                    cx.notify();
                }
            });
            if told.is_err() {
                break;
            }
        }
    })
    .detach();
}

pub(super) fn downloading(shell: &Shell) -> Option<&'static str> {
    shell.dictation_page.download.as_ref().map(|d| d.model)
}

fn follow(shell: &mut Shell, model: &'static Model, event: Event) {
    let st = &mut shell.dictation_page;
    match event {
        Event::Progress { done, .. } => {
            if let Some(download) = &mut st.download {
                download.done = done;
            }
        }
        Event::Downloaded => {
            st.download = None;
            // Just asked for: it is the one to use.
            use_known(shell, model.id);
        }
        Event::Error { problem, detail } => {
            st.download = None;
            st.failed = Some((model.id, problem, detail));
            refresh(shell);
        }
        _ => {}
    }
}

/// What is downloaded stays: the next download goes on from there.
pub(super) fn cancel(shell: &mut Shell) {
    shell.dictation_page.download = None;
    refresh(shell);
}

pub(super) fn use_known(shell: &mut Shell, id: &str) {
    let mut choice = prefs::dictation();
    choice.use_known(id);
    prefs::set_dictation(choice);
    refresh(shell);
}

pub(super) fn use_own(shell: &mut Shell, folder: PathBuf) {
    let mut choice = prefs::dictation();
    choice.use_own(folder);
    prefs::set_dictation(choice);
    refresh(shell);
}

pub(super) fn forget_own(shell: &mut Shell) {
    let mut choice = prefs::dictation();
    choice.forget_own();
    prefs::set_dictation(choice);
    refresh(shell);
}

/// Deletes the files of a downloaded model.
pub(super) fn delete(
    shell: &mut Shell,
    id: &'static str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.dictation_page;
    st.deleting = None;
    st.failed = None;
    let Some(folder) = dictation::models_folder().map(|models| models.join(id)) else {
        return;
    };
    dictation::release(shell, cx);
    let gone = cx.background_spawn(async move {
        // The program that read it takes a moment to end, and Windows keeps its files until then.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&folder).is_ok() || !folder.exists() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        std::fs::remove_dir_all(&folder).map_err(|e| e.to_string())
    });
    cx.spawn_in(window, async move |this, cx| {
        let gone = gone.await;
        let _ = this.update(cx, |shell, cx| {
            if let Err(why) = gone {
                shell.dictation_page.failed = Some((id, Problem::Disk, why));
            }
            refresh(shell);
            cx.notify();
        });
    })
    .detach();
}

/// Takes a model of the disk, from its folder or from one of its files: Windows cannot let the
/// person pick either one in the same window.
pub(super) fn pick(files: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files,
        directories: !files,
        multiple: false,
        prompt: Some(tr("ui.dictation.own.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update(cx, |shell, cx| {
            let folder = folder_of(&path).to_path_buf();
            if model_files(&folder).is_some() {
                shell.dictation_page.refused = None;
                use_own(shell, folder);
            } else {
                shell.dictation_page.refused = Some(path);
            }
            cx.notify();
        });
    })
    .detach();
}
