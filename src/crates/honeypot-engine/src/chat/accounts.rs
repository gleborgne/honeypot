//! The account of its harness a chat works under. Its journal says which one; it changes for the
//! next turn.

use honeypot_core::projection::{self, AccountInUse};
use honeypot_core::{AccountSwitched, AgentOutOfCredit, ExecutionEvent, SwitchCause};

use crate::accounts::{AccountUser, Working, key_of};
use crate::error::EngineError;
use crate::execution::Engine;
use crate::execution::ctx::Services;
use crate::scheduler::QuotaKey;
use crate::sync::lock;
use crate::turns::Outgoing;

use super::{CHAT_AGENT, ChatCtx, ChatSpec, Chats, step};

impl ChatCtx {
    /// The key of the account chosen for the chat. `None`: it never started.
    pub(super) fn chosen(&self) -> Option<QuotaKey> {
        let state = lock(&self.state);
        let pinned = state.pinned.as_ref()?;
        Some(key_of(self.spec.agent.harness, pinned.account.as_ref()))
    }

    /// Journals an account and keeps it for the next sessions.
    fn take_account(&self, event: ExecutionEvent) -> Result<(), EngineError> {
        if let ExecutionEvent::AccountSwitched(AccountSwitched { harness, to, .. }) = &event {
            lock(&self.state).pinned = Some(AccountInUse {
                harness: *harness,
                account: to.clone(),
                switched: true,
            });
        }
        self.append(event)
    }
}

impl Chats {
    /// The live chats that work under `account`.
    pub fn users_of(&self, account: &QuotaKey) -> Vec<AccountUser> {
        lock(&self.live)
            .values()
            .filter(|ctx| ctx.chosen().as_ref() == Some(account))
            .map(|ctx| AccountUser::Chat {
                project: ctx.spec.project.clone(),
                chat: ctx.spec.chat.clone(),
            })
            .collect()
    }
}

impl Services {
    fn chat_account(&self, ctx: &ChatCtx) -> Working {
        let pinned = lock(&ctx.state).pinned.clone();
        self.working(ctx.spec.agent.harness, pinned.as_ref())
    }

    /// The account the next session starts under: the chosen one, the default one when that one
    /// was removed, or the next one when nothing is left of it and the person allows it.
    pub(super) fn settled_account(&self, ctx: &ChatCtx) -> Result<Working, EngineError> {
        let account = self.chat_account(ctx);
        if let Some(chosen) = ctx.chosen()
            && chosen != account.key
        {
            let from = Working {
                named: lock(&ctx.state)
                    .pinned
                    .as_ref()
                    .and_then(|p| p.account.clone()),
                key: chosen,
                ..account.clone()
            };
            ctx.take_account(self.switch_event(&from, &account.key, SwitchCause::Removed)?)?;
        }
        if self.quota.is_paused(&account.key) && self.leave_chat_account(ctx, &account.key)? {
            return Ok(self.chat_account(ctx));
        }
        Ok(account)
    }

    /// The chat leaves `from` for `to`. `false`: it is there already.
    fn switch_chat(
        &self,
        ctx: &ChatCtx,
        from: &QuotaKey,
        to: &QuotaKey,
        cause: SwitchCause,
    ) -> Result<bool, EngineError> {
        {
            let _switching = lock(&self.quota.switching);
            let now = self.chat_account(ctx);
            if now.key == *to {
                return Ok(false);
            }
            if now.key != *from {
                return Ok(true);
            }
            ctx.take_account(self.switch_event(&now, to, cause)?)?;
        }
        tracing::info!(chat = %ctx.spec.chat, %from, %to, ?cause, "the chat changes account");
        self.restore_account(to);
        Ok(true)
    }

    /// Whether the chat goes on under another account now that nothing is left of `from`.
    fn leave_chat_account(&self, ctx: &ChatCtx, from: &QuotaKey) -> Result<bool, EngineError> {
        if self.chat_account(ctx).key != *from {
            return Ok(true);
        }
        match self.next_account(from) {
            Some(next) => self.switch_chat(ctx, from, &next, SwitchCause::Exhausted),
            None => Ok(false),
        }
    }

    /// Until somebody chose another account than `from` for the chat.
    pub(super) async fn chat_left(&self, ctx: &ChatCtx, from: &QuotaKey) {
        let left = || (self.chat_account(ctx).key != *from).then_some(());
        self.quota.until(left).await;
    }

    /// Nothing is left of `account`: waits until the chat can go on, under it or another one.
    /// `false`: it was stopped.
    pub(super) async fn chat_credit(
        &self,
        ctx: &ChatCtx,
        account: &Working,
        unanswered: &Outgoing,
    ) -> Result<bool, EngineError> {
        ctx.append(ExecutionEvent::AgentOutOfCredit(AgentOutOfCredit {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            harness: account.key.harness,
            account: account.named.clone(),
            text: unanswered.message().text,
            attachments: unanswered.all_attachments(),
        }))?;
        self.quota.pause(account.key.clone());
        if self.leave_chat_account(ctx, &account.key)? {
            return Ok(true);
        }
        lock(&ctx.state).out_of_credit = true;
        let credit = self.quota.until(|| {
            let goes_on = self.chat_account(ctx).key != account.key
                || !self.quota.is_paused(&account.key)
                || self.next_account(&account.key).is_some();
            goes_on.then_some(())
        });
        // A message of the human asks to try again.
        let called = async {
            while !ctx.inbox.is_called() {
                ctx.inbox.news().await;
            }
        };
        let goes_on = tokio::select! {
            () = credit => true,
            () = called => true,
            () = ctx.stop.notified() => false,
        };
        lock(&ctx.state).out_of_credit = false;
        Ok(goes_on)
    }
}

impl Engine {
    /// The chat goes on under `to` from its next turn. `false`: it already does.
    pub async fn switch_chat_account(
        &self,
        spec: ChatSpec,
        to: &QuotaKey,
    ) -> Result<bool, EngineError> {
        let services = &self.services;
        let harness = spec.agent.harness;
        {
            let _starting = services.chats.starting.lock().await;
            if let Some(ctx) = services.chats.open(&spec.chat).await {
                let from = services.chat_account(&ctx).key;
                return services.switch_chat(&ctx, &from, to, SwitchCause::Human);
            }
            let mut closed = self.open_closed_chat(&spec.project, &spec.chat)?;
            let from = services.working(harness, closed.accounts.get(harness));
            if from.key == *to {
                return Ok(false);
            }
            closed.append(services.switch_event(&from, to, SwitchCause::Human)?)?;
            services.restore_account(to);
        }
        // What had no answer is asked again.
        let path = services.layout.chat_events(&spec.project, &spec.chat);
        let events = honeypot_store::read_from::<ExecutionEvent>(&path, 0)?;
        if projection::unanswered(&events, CHAT_AGENT).is_some() {
            self.open_chat(spec).await?;
        }
        Ok(true)
    }
}
