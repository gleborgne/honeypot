//! Which task takes the place of the open one when it goes away.

use honeypot_core::TaskId;

/// The task just under `gone` in the list, else the one just above. `None` when `gone` is alone
/// or not in the list.
pub fn neighbour(listed: &[TaskId], gone: &TaskId) -> Option<TaskId> {
    let at = listed.iter().position(|task| task == gone)?;
    let above = || at.checked_sub(1).and_then(|ix| listed.get(ix));
    listed.get(at + 1).or_else(above).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(listed: &[&str], gone: &str) -> Option<String> {
        let listed: Vec<TaskId> = listed.iter().map(|id| TaskId::from(*id)).collect();
        neighbour(&listed, &TaskId::from(gone)).map(|task| task.to_string())
    }

    #[test]
    fn the_next_task_takes_the_place() {
        assert_eq!(after(&["a", "b", "c"], "a").as_deref(), Some("b"));
        assert_eq!(after(&["a", "b", "c"], "b").as_deref(), Some("c"));
    }

    #[test]
    fn the_last_task_leaves_its_place_to_the_one_above() {
        assert_eq!(after(&["a", "b", "c"], "c").as_deref(), Some("b"));
    }

    #[test]
    fn nothing_takes_the_place_of_a_task_alone_or_not_listed() {
        assert_eq!(after(&["a"], "a"), None);
        assert_eq!(after(&["a", "b"], "z"), None);
        assert_eq!(after(&[], "a"), None);
    }
}
