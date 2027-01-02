//! Revalidate recent transcripts without resending the tool history. The
//! service returns live controls on every request, even on a revision hit.
use super::*;

#[derive(Clone)]
struct Page {
    path: String,
    revision: String,
    value: Arc<AgentTranscript>,
}

#[derive(Default)]
pub(super) struct Pages(VecDeque<Page>);

impl HttpClient {
    pub(super) fn transcript_page(
        &self,
        execution: &ExecutionId,
        agent: &str,
        limit: usize,
    ) -> ClientResult<Arc<AgentTranscript>> {
        let path = format!(
            "/executions/{}/sessions/{}/transcript?limit={limit}",
            segment(execution.as_str()),
            segment(agent)
        );
        let previous = lock(&self.transcripts)
            .0
            .iter()
            .find(|p| p.path == path)
            .cloned();
        let request = match &previous {
            Some(p) => format!("{path}&known={}", segment(&p.revision)),
            None => path.clone(),
        };
        let text = self.send(Method::GET, &request, None)?;
        let mut raw: api::ApiTranscript =
            serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))?;
        let revision = raw.revision.clone();
        // Apart from what is kept: the revision says nothing of it.
        let typed = raw.typed.take();
        let value = merge(raw, previous.as_ref())?;
        // Never pin unbounded full-history responses. A hit can only reference
        // a page that already met this size constraint.
        if let Some(revision) = revision
            && text.len() <= 512 * 1024
        {
            let mut pages = lock(&self.transcripts);
            pages.0.retain(|p| p.path != path);
            pages.0.push_front(Page {
                path,
                revision,
                value: value.clone(),
            });
            pages.0.truncate(4);
        }
        Ok(with_typed(value, typed))
    }
}

fn with_typed(mut value: Arc<AgentTranscript>, typed: Option<Value>) -> Arc<AgentTranscript> {
    if let Some(typed) = typed {
        let entries = api::transcript_entries(&[typed]);
        Arc::make_mut(&mut value).entries.extend(entries);
    }
    value
}

fn merge(raw: api::ApiTranscript, previous: Option<&Page>) -> ClientResult<Arc<AgentTranscript>> {
    let unchanged = raw.unchanged;
    let known = previous
        .filter(|p| raw.revision.as_ref() == Some(&p.revision) && p.value.agent == raw.agent);
    let mut next = api::agent_transcript(raw);
    if unchanged {
        let old = &known
            .ok_or_else(|| ClientError::BadResponse("unknown transcript revision".into()))?
            .value;
        if old.conversation == next.conversation
            && old.live == next.live
            && old.has_older == next.has_older
        {
            return Ok(old.clone());
        }
        next.entries.clone_from(&old.entries);
    }
    Ok(Arc::new(next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn revalidation_keeps_entries_and_refreshes_controls() {
        let json = json!({"agent":"dev", "revision":"one", "has_older":true,
            "entries":[{"seq":5,"ts":"2026-01-01T00:00:00Z","kind":"agent_message","text":"done"}]});
        let value = merge(serde_json::from_value(json).unwrap(), None).unwrap();
        let page = Page {
            path: "test".into(),
            revision: "one".into(),
            value,
        };
        let mut reply = json!({"agent":"dev","revision":"one","has_older":true,"unchanged":true});
        let read = |reply: Value| merge(serde_json::from_value(reply).unwrap(), Some(&page));
        assert!(Arc::ptr_eq(&page.value, &read(reply.clone()).unwrap()));
        reply["next"] = json!({"model":"other"});
        let changed = read(reply.clone()).unwrap();
        assert_eq!(changed.conversation.model.as_deref(), Some("other"));
        assert_eq!(changed.entries.len(), 1);
        assert!(changed.has_older);
        // What it writes now follows what is kept, and is not kept with it.
        let typed =
            json!({"seq":6,"ts":"2026-01-01T00:00:01Z","kind":"agent_message","text":"One."});
        let writing = with_typed(page.value.clone(), Some(typed));
        assert_eq!((writing.entries.len(), page.value.entries.len()), (2, 1));
        reply["revision"] = json!("wrong");
        assert!(read(reply).is_err());
    }
}
