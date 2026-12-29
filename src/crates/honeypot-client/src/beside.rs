//! A conversation with one more agent of a task: what the app and the phones do around its launch.

use std::thread::sleep;
use std::time::{Duration, Instant};

use honeypot_core::{AgentRef, ExecutionId};

use crate::board::RunAgents;
use crate::description::{extension_for, image_link, next_capture_name};
use crate::{ClientError, ClientResult, ImageAttachment, UploadedAttachment};

/// How long the agent of a new run may take to appear: longer, it waits for its turn.
const PATIENCE: Duration = Duration::from_secs(8);
const PAUSE: Duration = Duration::from_millis(200);

/// The first words of the human with their pictures: each one is stored with the images of the
/// task by `store` (name, media type, bytes), and the words link to it.
pub fn with_pictures(
    text: &str,
    images: Vec<ImageAttachment>,
    store: impl Fn(&str, &str, Vec<u8>) -> ClientResult<UploadedAttachment>,
) -> ClientResult<String> {
    let mut words = text.trim().to_owned();
    let mut taken: Vec<String> = Vec::new();
    for image in images {
        let ext = extension_for(&image.media_type).unwrap_or("png");
        let file = loop {
            let name = next_capture_name(taken.iter().map(String::as_str), ext);
            taken.push(name.clone());
            match store(&name, &image.media_type, image.bytes.clone()) {
                Ok(stored) => break stored.file,
                // The task has an image of this name: the next number.
                Err(ClientError::Api { code, .. }) if code == "attachment_exists" => {}
                Err(error) => return Err(error),
            }
        };
        if !words.is_empty() {
            words.push_str("\n\n");
        }
        words.push_str(&image_link(&file));
    }
    Ok(words)
}

/// The agent of a run that was just started. `None`: it did not appear in time, it will be in the
/// list of the agents.
pub fn first_agent(
    run: &ExecutionId,
    read: impl Fn() -> ClientResult<Vec<RunAgents>>,
) -> Option<AgentRef> {
    let start = Instant::now();
    loop {
        // A reading that fails says nothing of the launch, which succeeded.
        let runs = read().unwrap_or_default();
        let found = runs.iter().find(|known| known.execution == *run);
        if let Some(agent) = found.and_then(|run| run.agents.first()) {
            return Some(AgentRef {
                execution: run.clone(),
                agent: agent.id.clone(),
            });
        }
        if start.elapsed() > PATIENCE {
            return None;
        }
        sleep(PAUSE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_words_link_to_their_pictures_under_free_names() {
        let stored = RefCell::new(vec!["capture-1.png".to_owned()]);
        let image = || ImageAttachment {
            name: "a.png".into(),
            media_type: "image/png".into(),
            bytes: vec![1],
        };
        let words = with_pictures(" Look ", vec![image(), image()], |name, _, _| {
            if stored.borrow().iter().any(|n| n == name) {
                return Err(ClientError::Api {
                    code: "attachment_exists".into(),
                    message: String::new(),
                });
            }
            stored.borrow_mut().push(name.to_owned());
            Ok(UploadedAttachment {
                id: String::new(),
                file: name.to_owned(),
                media_type: "image/png".into(),
                size: 1,
                path: String::new(),
            })
        });
        assert_eq!(
            words.unwrap(),
            "Look\n\n![capture 2](attachments/capture-2.png)\n\n![capture 3](attachments/capture-3.png)"
        );
    }
}
