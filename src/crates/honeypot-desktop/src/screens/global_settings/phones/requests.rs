//! What the page asks the service, off the UI thread.

use gpui_kit::*;
use honeypot_client::*;
use honeypot_core::mobile::{MobileChange, MobileChannel};

use super::changes::{Answer, Change};
use crate::app::Shell;
use crate::screens::global_settings::run;

/// Reads where the phone access stands. Called on entry, then every few seconds: a phone that
/// pairs shows up this way.
pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.phones.loading || shell.phones.busy {
        return;
    }
    shell.phones.loading = true;
    let stamp = shell.phones.stamp();
    run(
        shell,
        window,
        cx,
        |client| client.mobile_status(),
        move |shell, result, _, _| {
            let st = &mut shell.phones;
            st.loading = false;
            if st.stamp() != stamp {
                return;
            }
            match result {
                Ok(status) => st.accept(status),
                // A status already on screen stays.
                Err(e) => st.load_error = Some(e.to_string()),
            }
        },
    );
}

/// One change, then the status it leaves.
fn change(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    what: Change,
    job: impl FnOnce(&dyn ServiceClient) -> Answer + Send + 'static,
) {
    let ticket = shell.phones.begin(what);
    run(
        shell,
        window,
        cx,
        // `run` wants a result of its own: the two outcomes of the job travel inside it.
        |client| Ok(job(client)),
        move |shell, answer, _, _| {
            shell
                .phones
                .finish(what, ticket, answer.and_then(|answer| answer));
        },
    );
    cx.notify();
}

pub(super) fn set_channel(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    channel: MobileChannel,
    on: bool,
) {
    let mut wanted = MobileChange::default();
    match channel {
        MobileChannel::Tailscale => wanted.tailscale = Some(on),
        MobileChannel::Lan => wanted.lan = Some(on),
    }
    shell.phones.firewall = None;
    change(shell, window, cx, Change::Channel(channel), move |client| {
        client.set_mobile(wanted).map(Ok)
    });
}

pub(super) fn start_pairing(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    channel: MobileChannel,
) {
    shell.phones.outcome = None;
    change(shell, window, cx, Change::Pairing, move |client| {
        client.start_mobile_pairing(channel)?;
        Ok(client.mobile_status())
    });
}

pub(super) fn cancel_pairing(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    change(shell, window, cx, Change::Pairing, |client| {
        client.cancel_mobile_pairing()?;
        Ok(client.mobile_status())
    });
}

pub(super) fn revoke(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>, id: String) {
    shell.phones.outcome = None;
    change(shell, window, cx, Change::Pairing, move |client| {
        client.revoke_mobile_device(&id)?;
        Ok(client.mobile_status())
    });
}
