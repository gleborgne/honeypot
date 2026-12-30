//! A task written from a ticket: what was typed in the search, and the text of the task.

use honeypot_client::board::BoardTask;
use honeypot_core::Ticket;

/// The link of a ticket was pasted, rather than words to search.
pub fn is_link(typed: &str) -> bool {
    let typed = typed.trim();
    typed.contains("://") && !typed.contains(char::is_whitespace)
}

/// The ticket as the text of a task: its first line gives the title.
pub fn text_of(ticket: &Ticket) -> String {
    let title = ticket.title.trim();
    match ticket.body.trim() {
        "" => format!("# {title}"),
        body => format!("# {title}\n\n{body}"),
    }
}

/// The text of the box once a ticket is imported. What the user wrote stays first; the text of
/// the ticket chosen before, left as it was, goes away.
pub fn with_ticket(written: &str, before: Option<&str>, ticket: &Ticket) -> String {
    let written = written.trim();
    if written.is_empty() || before.is_some_and(|before| before.trim() == written) {
        return text_of(ticket);
    }
    format!("{written}\n\n{}", text_of(ticket))
}

/// A task was already made from this ticket.
pub fn has_task(board: &[BoardTask], url: &str) -> bool {
    let bare = |url: &str| url.trim().trim_end_matches('/').to_lowercase();
    let url = bare(url);
    board
        .iter()
        .filter_map(|task| task.ticket_url.as_deref())
        .any(|known| bare(known) == url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_title::title_of;
    use honeypot_client::board::{BoardClient, NewTask};
    use honeypot_client::{TicketsClient, mock::MockClient};

    fn ticket(title: &str, body: &str) -> Ticket {
        Ticket {
            title: title.into(),
            body: body.into(),
            ..Ticket::default()
        }
    }

    #[test]
    fn a_link_is_not_a_search() {
        assert!(is_link(" https://github.com/a/b/issues/1 "));
        for words in ["12", "sort the list", "see https://a.b/c now", ""] {
            assert!(!is_link(words), "{words}");
        }
    }

    #[test]
    fn the_ticket_never_erases_what_was_written() {
        let first = ticket("Sort", "By hour.\n");
        let text = with_ticket("", None, &first);
        assert_eq!(text, "# Sort\n\nBy hour.");
        assert_eq!(title_of(&text), "Sort");
        let second = ticket("Filter", "");
        assert_eq!(with_ticket(&text, Some(&text), &second), "# Filter");
        assert_eq!(
            with_ticket("Mine", Some(&text), &second),
            "Mine\n\n# Filter"
        );
    }

    #[test]
    fn a_ticket_with_a_task_is_known_again() {
        let client = MockClient::new();
        let account = client.ticket_accounts().unwrap().unwrap().remove(0);
        let line = client.tickets(&account.id, "sessions").unwrap().remove(0);
        assert!(!has_task(&client.board().unwrap(), &line.url));
        let ticket = client.ticket(&line.url).unwrap();
        let task = client
            .add_task(NewTask {
                title: ticket.title,
                ticket_url: Some(ticket.url),
                ..NewTask::default()
            })
            .unwrap();
        assert!(has_task(
            &client.board().unwrap(),
            &format!("{}/", line.url)
        ));
        let made = client.board_task(&task).unwrap();
        assert_eq!(made.ticket_url.as_deref(), Some(line.url.as_str()));
    }
}
