//! The orchestrations of each project, kept while the events of the service arrive: they say when
//! the root folder changes. Without them, each read asks again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use honeypot_core::ProjectId;
use serde_json::Value;

use crate::{ClientResult, ServiceEvent};

/// Name of an orchestration → its definition.
pub(crate) type ByName = HashMap<String, Value>;

/// For a change nobody announced.
const LASTS: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Definitions(Mutex<Kept>);

#[derive(Default)]
struct Kept {
    live: bool,
    /// Bumped each time all is forgotten: a read that started before is not kept.
    era: u64,
    known: HashMap<ProjectId, (Instant, Arc<ByName>)>,
}

impl Definitions {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(super) fn hear(&self, event: &ServiceEvent) {
        let forget = match event {
            ServiceEvent::Connected | ServiceEvent::Disconnected(_) | ServiceEvent::Changed => true,
            ServiceEvent::Touched(change) => change.is_everything(),
            ServiceEvent::Log { .. } | ServiceEvent::Ready => false,
        };
        let mut kept = self.kept();
        match event {
            ServiceEvent::Connected => kept.live = true,
            ServiceEvent::Disconnected(_) => kept.live = false,
            _ => {}
        }
        if forget {
            kept.era += 1;
            kept.known.clear();
        }
    }

    /// Those of a project. None when they cannot be read: a card does without, and asks again.
    pub(super) fn of(
        &self,
        project: &ProjectId,
        read: impl FnOnce() -> ClientResult<ByName>,
    ) -> Arc<ByName> {
        let era = {
            let kept = self.kept();
            if let Some((at, known)) = kept.known.get(project)
                && at.elapsed() < LASTS
            {
                return Arc::clone(known);
            }
            kept.era
        };
        let Ok(read) = read() else {
            return Arc::default();
        };
        let read = Arc::new(read);
        let mut kept = self.kept();
        if kept.live && kept.era == era {
            let entry = (Instant::now(), Arc::clone(&read));
            kept.known.insert(project.clone(), entry);
        }
        read
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use honeypot_api::changes::{Change, Topic};

    use super::*;

    #[test]
    fn they_are_read_once_until_the_root_folder_changes() {
        let (kept, project, reads) = (Definitions::default(), "demo".into(), Cell::new(0));
        let ask = || {
            kept.of(&project, || {
                reads.set(reads.get() + 1);
                Ok(ByName::new())
            });
            reads.get()
        };
        assert_eq!((ask(), ask()), (1, 2), "nobody listens: nothing is kept");
        kept.hear(&ServiceEvent::Connected);
        assert_eq!((ask(), ask()), (3, 3));
        let talk = Change::in_task("t1".into(), &[Topic::Talk]);
        kept.hear(&ServiceEvent::Touched(talk));
        assert_eq!(ask(), 3);
        kept.hear(&ServiceEvent::Touched(Change::of(&[Topic::Everything])));
        assert_eq!(ask(), 4);
    }

    #[test]
    fn a_read_from_before_a_change_is_not_kept() {
        let (kept, project) = (Definitions::default(), "demo".into());
        kept.hear(&ServiceEvent::Connected);
        kept.of(&project, || {
            kept.hear(&ServiceEvent::Changed);
            Ok(ByName::new())
        });
        assert!(kept.kept().known.is_empty());
    }
}
