//! The remarks of the human on the documents of the demo tasks, until they send them.

use super::*;
use crate::mock::MockClient;
use crate::results::{NewRemark, SendRemarks, SentRemarks};

fn refused(code: &str, message: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: message.into(),
    }
}

impl MockClient {
    pub(super) fn kept_remarks(&self, task: &TaskId) -> ClientResult<Vec<Remark>> {
        let s = self.lock();
        s.card(task)?;
        let remarks = s.board.results.remarks.iter().filter(|(t, _)| t == task);
        Ok(remarks.map(|(_, remark)| remark.clone()).collect())
    }

    pub(super) fn keep_remark(
        &self,
        task: &TaskId,
        document: &str,
        new: &NewRemark,
    ) -> ClientResult<Remark> {
        self.document(task, document)?;
        if new.quote.trim().is_empty() || new.text.trim().is_empty() {
            return Err(refused("invalid_remark", "write the remark"));
        }
        let mut s = self.lock();
        let results = &mut s.board.results;
        let remark = Remark {
            id: format!("remark-{}", results.next_note),
            at: Timestamp::now(),
            text: new.text.trim().into(),
            document: document.into(),
            version: new.version,
            quote: new.quote.clone(),
            places: new.places.clone(),
        };
        results.next_note += 1;
        results.remarks.push((task.clone(), remark.clone()));
        s.changed();
        Ok(remark)
    }

    pub(super) fn change_remark(
        &self,
        task: &TaskId,
        id: &str,
        text: &str,
    ) -> ClientResult<Remark> {
        let mut s = self.lock();
        let mut remarks = s.board.results.remarks.iter_mut();
        let (_, remark) = remarks
            .find(|(t, r)| t == task && r.id == id)
            .ok_or_else(|| ClientError::NotFound(id.into()))?;
        remark.text = text.trim().into();
        let remark = remark.clone();
        s.changed();
        Ok(remark)
    }

    /// Takes them out, in the order of `ids`: all of them, or none.
    pub(super) fn drop_remarks(&self, task: &TaskId, ids: &[String]) -> ClientResult<Vec<Remark>> {
        let mut s = self.lock();
        let kept = &mut s.board.results.remarks;
        let find = |id: &String| kept.iter().find(|(t, r)| t == task && r.id == *id);
        let found: Option<Vec<Remark>> = ids
            .iter()
            .map(|id| find(id).map(|(_, remark)| remark.clone()))
            .collect();
        let found = found.ok_or_else(|| refused("remarks_changed", "read them again"))?;
        kept.retain(|(t, r)| t != task || !ids.contains(&r.id));
        s.changed();
        Ok(found)
    }

    pub(super) fn give_remarks(
        &self,
        task: &TaskId,
        document: &str,
        send: &SendRemarks,
    ) -> ClientResult<SentRemarks> {
        let author = self.document(task, document)?.summary.updated_by;
        let agent = author.actor.agent().cloned();
        let agent = agent.ok_or_else(|| refused("nobody_to_write_to", "no agent wrote it"))?;
        let remarks = self.drop_remarks(task, &send.ids)?;
        let mut parts: Vec<String> = send.message.iter().cloned().collect();
        parts.extend((remarks.iter()).map(|r| format!("> {}\n\n{}", r.quote, r.text)));
        let mut s = self.lock();
        let message = ThreadItem::Message {
            from: Actor::Human,
            to: Some(agent),
            text: parts.join("\n\n"),
            attachments: Vec::new(),
            delivered: false,
            message: Some(format!("demo:{}", s.board.next_entry)),
        };
        s.board.push(task, message);
        s.changed();
        Ok(SentRemarks { to: author })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::ResultsClient;

    #[test]
    fn remarks_wait_then_leave_in_one_message() {
        let client = MockClient::new();
        let task = TaskId::from(BIG_TASK);
        let document = "audit-performance";
        let entries = client.thread(&task).unwrap().entries.len();
        let add = |quote: &str, text: &str| {
            let new = NewRemark {
                version: 2,
                quote: quote.into(),
                text: text.into(),
                places: Vec::new(),
            };
            client.add_remark(&task, document, &new)
        };
        assert!(add("Les images", " ").is_err());
        let one = add("Les images", "Lesquelles ?").unwrap();
        let two = add("Le menu", "Plus tard").unwrap();
        client.edit_remark(&task, &two.id, "Maintenant").unwrap();
        assert_eq!(client.remarks(&task).unwrap()[1].text, "Maintenant");
        assert_eq!(client.thread(&task).unwrap().entries.len(), entries);

        let send = SendRemarks {
            ids: vec![one.id, two.id],
            message: Some("Bien vu.".into()),
        };
        client.send_remarks(&task, document, &send).unwrap();
        assert!(client.remarks(&task).unwrap().is_empty());
        assert_eq!(client.thread(&task).unwrap().entries.len(), entries + 1);
        assert!(client.send_remarks(&task, document, &send).is_err());
    }
}
