//! The listeners of the engine events and of the chats.

use honeypot_engine::EngineEvent;
use std::sync::Arc;
use tokio::sync::broadcast;

use super::{Core, Frame};

impl Core {
    // -- background + shutdown ----------------------------------------------

    /// Forwards what the engine emits that the service must remember (task proposals).
    pub fn spawn_engine_listener(self: &Arc<Self>) {
        self.spawn_chat_forwarder();
        let core = Arc::clone(self);
        let mut rx = core.engine.subscribe();
        let mut cleanup = tokio::time::interval(std::time::Duration::from_secs(30));
        let mut stop = core.subscribe_shutdown();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    _ = cleanup.tick() => {
                        core.recent.prune(std::time::Instant::now());
                        core.transcript.prune();
                    }
                    event = rx.recv() => match event {
                        Ok(EngineEvent::Journal { execution, envelope }) => {
                            core.transcript.after_append(&execution);
                            crate::api::on_execution_event(&core, &execution, &envelope.event);
                        }
                        Ok(EngineEvent::TaskProposed { execution, proposal }) => {
                            core.add_proposal(&execution, proposal);
                        }
                        Ok(EngineEvent::PermissionLearned { execution, agent, tool, rule, scope, .. }) => {
                            // "Always allow" is written to the root folder (spec §5).
                            let core = Arc::clone(&core);
                            tokio::task::spawn_blocking(move || {
                                core.persist_learned(&execution, &agent, &tool, &rule, scope);
                            });
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            crate::batches::on_lost_events(&core);
                            crate::api::settle_teams(&core);
                        }
                        Ok(_) => {}
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        });
    }

    /// Forwards the chat journal events to the WebSocket frames.
    fn spawn_chat_forwarder(self: &Arc<Self>) {
        let core = Arc::clone(self);
        let mut rx = core.engine.subscribe_chats();
        let mut typed = core.engine.subscribe_chats_typed();
        let mut stop = core.subscribe_shutdown();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.changed() => break,
                    // One that is missed comes with the next paragraph, or with the message.
                    Ok((project, chat)) = typed.recv() => {
                        core.publish(Frame::ChatTyped { project, chat });
                    }
                    event = rx.recv() => match event {
                        Ok(event) => {
                            if !core.has_subscribers() { continue; }
                            let Ok(envelope) = serde_json::to_value(&event.envelope) else {
                                continue;
                            };
                            core.publish(Frame::ChatEvent {
                                project: event.project,
                                chat: event.chat,
                                envelope,
                            });
                        }
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            core.publish(Frame::Lagged { skipped });
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        });
    }
}
