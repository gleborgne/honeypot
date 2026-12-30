//! Several machines: each service keeps its own mark of the last visit. The screens ask one
//! [`Visit`], that answers for each task with the mark of its own machine.

use honeypot_core::{TaskId, Visit};
use honeypot_i18n::trf;
use jiff::Timestamp;

use super::since::mark_words;

/// What one machine knows of the visits, and its tasks.
pub struct MachineVisit<'a> {
    /// `None`: an older service that keeps no mark. Nothing of it is ever new.
    pub visit: Option<&'a Visit>,
    pub tasks: Vec<&'a TaskId>,
}

/// One visit for all of them. `None`: no machine keeps a mark.
pub fn together(machines: &[MachineVisit<'_>]) -> Option<Visit> {
    let known = || machines.iter().filter_map(|machine| machine.visit);
    // The oldest mark is the one of all; a task of a machine seen since is as if opened then.
    let first = known().min_by_key(|visit| visit.mark)?;
    let mut all = Visit::starting(first.mark);
    all.present_at = first.present_at;
    for machine in machines {
        if let Some(visit) = machine.visit {
            all.opened.extend(visit.opened.clone());
            all.read.extend(visit.read.clone());
            all.summaries.extend(visit.summaries.clone());
        }
        for task in &machine.tasks {
            let seen = match machine.visit {
                Some(visit) => {
                    let opened = visit.opened.get(*task).copied();
                    opened.map_or(visit.mark, |at| at.max(visit.mark))
                }
                None => Timestamp::MAX,
            };
            if seen > all.mark {
                all.opened.insert((*task).clone(), seen);
            }
        }
    }
    Some(all)
}

/// When each machine was last visited, for the band: "yesterday, 18:40" for the only one, else
/// each with its name.
pub fn words(marks: &[(String, Timestamp)], now: Timestamp) -> Option<String> {
    match marks {
        [] => None,
        [(_, mark)] => Some(mark_words(*mark, now)),
        several => {
            let named = several.iter().map(|(name, mark)| {
                let pair = [("name", name.clone()), ("when", mark_words(*mark, now))];
                trf("ui.since.on_machine", &pair)
            });
            Some(named.collect::<Vec<_>>().join(" · "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::sample::{ago, noon, visit};

    #[test]
    fn a_task_is_new_by_the_mark_of_its_own_machine() {
        let ids = ["here", "seen", "tower", "old"].map(TaskId::from);
        let [here, seen, tower, old] = &ids;
        let mut home = visit(60);
        home.opened.insert(seen.clone(), ago(20));
        let away = visit(10);
        let machine = |visit, tasks| MachineVisit { visit, tasks };
        let machines = [
            machine(Some(&home), vec![here, seen]),
            machine(Some(&away), vec![tower]),
            machine(None, vec![old]),
        ];
        let all = together(&machines).unwrap();
        let new = |task: &TaskId| [70, 30, 15, 5].map(|minutes| all.is_new(task, ago(minutes)));
        assert_eq!(new(here), [false, true, true, true]);
        assert_eq!(new(seen), [false, false, true, true]);
        assert_eq!(new(tower), [false, false, false, true]);
        assert_eq!(new(old), [false; 4]);
        assert_eq!(together(&machines[2..]), None);
        // Alone, a machine says the same as before.
        for at in [70, 30, 5] {
            let alone = together(&machines[..1]).unwrap();
            assert_eq!(
                alone.is_new(seen, ago(at)),
                home.is_new(seen, ago(at)),
                "{at}"
            );
        }
    }

    #[test]
    fn the_band_names_the_machines_only_when_there_are_several() {
        let _fr = honeypot_i18n::use_locale_here("fr");
        let marks = [
            ("Cette machine".into(), ago(90)),
            ("atelier".into(), ago(30)),
        ];
        assert_eq!(words(&marks[..1], noon()).as_deref(), Some("10 h 30"));
        assert_eq!(
            words(&marks, noon()).as_deref(),
            Some("Cette machine : 10 h 30 · atelier : 11 h 30")
        );
        assert_eq!(words(&[], noon()), None);
    }
}
