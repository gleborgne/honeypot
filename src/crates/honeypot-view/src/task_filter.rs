//! The words typed above the tasks, on the Board and in the list of the Thread: which tasks they
//! keep. Applied to a finished [`Board`], so that its groups and its counts follow.

use honeypot_client::Decision;
use honeypot_client::board::BoardTask;

use crate::board::{Board, Group, Row};
use crate::text_search::find;

/// The words of what was typed. The `#` of a ticket number does not count.
pub fn words(query: &str) -> impl Iterator<Item = &str> {
    query
        .split_whitespace()
        .map(|word| match word.strip_prefix('#') {
            Some(number) if !number.is_empty() => number,
            _ => word,
        })
}

/// How a ticket is called: `PROJ-123`, `AB#4812`, or `#12` for a number alone. A link gives its
/// last part, so that the name of the site is not a word of every task.
pub fn ticket_name(ticket: &str) -> Option<String> {
    let ticket = ticket.trim();
    let name = match ticket.split_once("://") {
        None => ticket,
        Some((_, link)) => {
            let link = link.split(['?', '#']).next().unwrap_or(link);
            let (_, last) = link.trim_end_matches('/').rsplit_once('/')?;
            last
        }
    };
    if name.is_empty() {
        None
    } else if name.bytes().all(|b| b.is_ascii_digit()) {
        Some(format!("#{name}"))
    } else {
        Some(name.to_owned())
    }
}

/// Does `word` point at this ticket? A pasted link is compared with the whole link.
pub fn is_in_ticket(ticket: &str, word: &str) -> bool {
    if word.contains("://") {
        return find(ticket, word.trim_end_matches('/')).is_some();
    }
    ticket_name(ticket).is_some_and(|name| find(&name, word).is_some())
}

/// Every word is in the title, in the ticket number or in a branch. No word keeps every task.
pub fn keeps(task: &BoardTask, query: &str) -> bool {
    words(query).all(|word| {
        find(&task.title, word).is_some()
            || (task.ticket_url.as_deref()).is_some_and(|ticket| is_in_ticket(ticket, word))
            || task.branches.iter().any(|b| find(b, word).is_some())
    })
}

/// The board with only what the words keep. A proposal has only a title.
pub fn narrow(board: Board, query: &str) -> Board {
    if words(query).next().is_none() {
        return board;
    }
    keep_only(
        board,
        |task| keeps(task, query),
        |p| words(query).all(|word| find(&p.task_title, word).is_some()),
    )
}

/// The board with only these tasks and these proposals.
pub fn keep_only(
    mut board: Board,
    task: impl Fn(&BoardTask) -> bool,
    proposal: impl Fn(&Decision) -> bool,
) -> Board {
    for rows in [
        &mut board.your_turn,
        &mut board.pinned,
        &mut board.moving,
        &mut board.waiting,
        &mut board.later,
        &mut board.snoozed,
        &mut board.finished,
        &mut board.closed,
    ] {
        rows.retain(|row: &Row| task(&row.task));
    }
    board.proposals.retain(proposal);
    board
}

/// How many tasks the board shows, in every group, proposals included.
pub fn count(board: &Board) -> usize {
    let rows = Group::ALL.into_iter().map(|group| board.rows(group).len());
    rows.sum::<usize>() + board.proposals.len()
}

/// Nothing outside of "For later".
pub fn only_later(board: &Board) -> bool {
    let mut others = Group::ALL.into_iter().filter(|g| *g != Group::Later);
    others.all(|group| board.rows(group).is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::mock::MockClient;
    use honeypot_client::{BoardClient, ServiceClient};
    use jiff::Timestamp;

    fn task() -> BoardTask {
        let mut task = MockClient::new().board().unwrap().remove(0);
        task.title = "Thème sombre du tableau".into();
        task.ticket_url = Some("https://dev.azure.com/acme/shop/_workitems/edit/4812".into());
        task.branches = vec!["hp/dark-mode".into()];
        task
    }

    #[test]
    fn a_ticket_goes_by_its_number() {
        let name = |ticket| ticket_name(ticket).unwrap();
        assert_eq!(name("https://acme.atlassian.net/browse/PROJ-12"), "PROJ-12");
        assert_eq!(name("https://github.com/a/b/issues/7/?x=1#c"), "#7");
        assert_eq!(name("AB#4812"), "AB#4812");
        assert_eq!(ticket_name("  "), None);
        assert_eq!(ticket_name("https://acme.com"), None);
    }

    #[test]
    fn title_ticket_and_branch_find_a_task() {
        let task = task();
        for query in [
            "",
            "  ",
            "theme",
            "tableau SOMBRE",
            "#4812",
            "4812",
            "dark-mode",
            "sombre 4812",
            "https://dev.azure.com/acme/shop/_workitems/edit/4812/",
        ] {
            assert!(keeps(&task, query), "{query}");
        }
        for query in ["azure", "theme clair", "4813"] {
            assert!(!keeps(&task, query), "{query}");
        }
    }

    #[test]
    fn groups_and_counts_follow_the_words() {
        let client = MockClient::new();
        let tasks = client.board().unwrap();
        let (cards, inbox) = (client.kanban().unwrap(), client.inbox().unwrap());
        let all = crate::board::board(&tasks, &cards, &inbox, None, Timestamp::now());
        assert_eq!(count(&narrow(all.clone(), " ")), count(&all));
        let some = narrow(all.clone(), "4812");
        assert_eq!(count(&some), 1);
        assert_eq!(some.open(), 1);
        assert!(!only_later(&some));
        let (mut later, none) = (Board::default(), narrow(all.clone(), "zzz"));
        later.later = all.later.clone();
        assert!(only_later(&later) && only_later(&none));
        assert_eq!(narrow(all.clone(), "no such task"), Board::default());
        let first = all.moving[0].task.id.clone();
        let one = keep_only(all, |task| task.id == first, |_| false);
        assert_eq!((count(&one), one.moving.len()), (1, 1));
    }
}
