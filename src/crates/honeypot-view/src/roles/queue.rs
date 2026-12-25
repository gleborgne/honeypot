//! Choices made faster than the service keeps them: none is lost, and the page shows them at once.

use honeypot_client::RolesView;
use honeypot_core::roles::{RoleModel, TeamRole};

/// A role and its model; `None`: like the agent.
pub type Picked = (TeamRole, Option<RoleModel>);

/// One call at a time. The others wait for their turn, the last choice of each role only.
#[derive(Debug, Default)]
pub struct RoleQueue {
    running: bool,
    /// The choice on its way. `None` while the roles are read.
    sent: Option<Picked>,
    next: Vec<Picked>,
}

impl RoleQueue {
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// The roles may be read now. Otherwise the answer on its way brings them.
    pub fn read(&mut self) -> bool {
        !std::mem::replace(&mut self.running, true)
    }

    /// What to send now. `None`: it waits for its turn.
    pub fn choose(&mut self, role: TeamRole, model: Option<RoleModel>) -> Option<Picked> {
        self.next.retain(|(of, _)| *of != role);
        let picked = (role, model);
        if self.sent.as_ref() == Some(&picked) {
            return None;
        }
        self.next.push(picked);
        if self.running {
            return None;
        }
        self.finished()
    }

    /// The call ended, kept or refused: what to send next.
    pub fn finished(&mut self) -> Option<Picked> {
        self.sent = (!self.next.is_empty()).then(|| self.next.remove(0));
        self.running = self.sent.is_some();
        self.sent.clone()
    }

    /// The roles with the choices that are not kept yet.
    pub fn shown(&self, view: &RolesView) -> RolesView {
        let mut view = view.clone();
        for (role, model) in self.sent.iter().chain(&self.next) {
            let found = view.roles.iter_mut().find(|one| one.role == *role);
            if let Some(one) = found.filter(|one| one.choice != *model) {
                one.choice = model.clone();
                // Said of the choice before.
                one.fallback = None;
            }
        }
        view
    }
}
