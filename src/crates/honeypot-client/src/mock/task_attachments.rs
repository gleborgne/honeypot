//! The demo's task images: the running task `t-azure` has a description with two screenshots
//! inline and a third one no longer linked; `t-trans` has no description yet. Uploads, deletes
//! and description saves behave like the service (`409 attachment_exists`, `413`, `415`,
//! `409 task_closed`).

use honeypot_core::{ProjectId, TaskId};

use super::{MockClient, State};
use crate::description::{self, MAX_ATTACHMENT_BYTES};
use crate::*;

/// An image stored with a demo task.
#[derive(Clone)]
pub(super) struct MockFile {
    pub file: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// The task whose description shows the screenshots.
pub(super) const DESCRIBED: &str = "t-azure";
/// A task not started, with an empty description.
pub(super) const UNDESCRIBED: &str = "t-trans";

/// The description of [`DESCRIBED`]: user content of the demo, in French like the mockups.
pub(super) fn sample_description() -> String {
    "Le bandeau de connexion Azure AD s'affiche en double après une reconnexion \
     silencieuse. Retours de la recette du 12 :\n\n\
     1. Le bandeau apparaît deux fois en haut de la page.\n\
     2. Le bouton « Se reconnecter » ne fait rien au premier clic.\n\
     3. Après le second clic, la session revient mais le bandeau reste.\n\n\
     ![capture 1](attachments/capture-1.png)\n\n\
     Attendu : un seul bandeau, qui disparaît dès que la session revient.\n\n\
     ![capture 2](attachments/capture-2.png)\n"
        .into()
}

/// The seeded descriptions and criteria (the other tasks get a generic one).
pub(super) fn sample_details() -> std::collections::HashMap<TaskId, (String, Vec<String>)> {
    let mut details = std::collections::HashMap::new();
    details.insert(
        TaskId::from(DESCRIBED),
        (
            sample_description(),
            vec![
                "un seul bandeau après une reconnexion".into(),
                "le bandeau disparaît quand la session revient".into(),
            ],
        ),
    );
    details.insert(TaskId::from(UNDESCRIBED), (String::new(), vec![]));
    let mut describe = |task: &str, text: &str| {
        details.insert(TaskId::from(task), (text.to_owned(), vec![]));
    };
    describe(
        super::board::BIG_TASK,
        "Rendre le site plus rapide, en partant de l'audit d'Antigravity.\nLes points de l'audit \
         sont répartis en 7 lots. Chaque lot est relu par un autre agent avant la fusion.",
    );
    describe(
        "t-csv",
        "L'export des inscrits perd l'heure d'arrivée. Il faut la remettre dans le fichier.",
    );
    describe(
        "t-idee",
        "Lire la documentation des deux outils, puis faire un tableau : prix, installation, \
         alertes.",
    );
    details
}

/// The seeded images: two linked from the description, one left over, and the one of a point.
pub(super) fn sample_files() -> Vec<(TaskId, MockFile)> {
    let of_task = |task: &str, file: &str, accent: [u8; 3], bars: usize| {
        (
            TaskId::from(task),
            MockFile {
                file: file.into(),
                media_type: "image/png".into(),
                bytes: screenshot(accent, bars),
            },
        )
    };
    let png = |file: &str, accent, bars| of_task(DESCRIBED, file, accent, bars);
    vec![
        png("capture-1.png", [217, 119, 6], 2),
        png("capture-2.png", [22, 163, 74], 1),
        png("capture-3.png", [37, 99, 235], 3),
        of_task("t-mails", "capture-3.png", [37, 99, 235], 3),
    ]
}

/// A small fake screenshot: a window with a title bar, `bars` banners in `accent`, and
/// grey text lines.
pub fn screenshot(accent: [u8; 3], bars: usize) -> Vec<u8> {
    const W: u32 = 480;
    const H: u32 = 270;
    let mut img = image::RgbImage::from_pixel(W, H, image::Rgb([246, 246, 244]));
    let mut fill = |x0: u32, y0: u32, w: u32, h: u32, rgb: [u8; 3]| {
        for y in y0..(y0 + h).min(H) {
            for x in x0..(x0 + w).min(W) {
                img.put_pixel(x, y, image::Rgb(rgb));
            }
        }
    };
    fill(0, 0, W, 28, [41, 41, 46]);
    for (i, dot) in [[239, 68, 68], [234, 179, 8], [34, 197, 94]]
        .iter()
        .enumerate()
    {
        fill(12 + i as u32 * 16, 10, 8, 8, *dot);
    }
    for n in 0..bars as u32 {
        fill(24, 44 + n * 34, W - 48, 24, accent);
    }
    let top = 52 + bars as u32 * 34;
    for n in 0..6u32 {
        let width = [380, 300, 340, 220, 360, 260][n as usize];
        fill(24, top + n * 22, width, 8, [200, 200, 196]);
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a PNG in memory");
    png
}

impl State {
    fn description_of(&self, task: &TaskId) -> String {
        self.details
            .get(task)
            .map(|(d, _)| d.clone())
            .unwrap_or_default()
    }

    fn files_of(&self, task: &TaskId) -> impl Iterator<Item = &MockFile> {
        self.task_files
            .iter()
            .filter(move |(t, _)| t == task)
            .map(|(_, f)| f)
    }

    pub(super) fn check_open(&self, task: &TaskId) -> ClientResult<()> {
        if self.closed.iter().any(|(card, _)| &card.id == task) {
            return Err(ClientError::Api {
                code: "task_closed".into(),
                message: "the task is closed".into(),
            });
        }
        if !self.tasks.iter().any(|t| &t.id == task) {
            return Err(ClientError::NotFound(task.to_string()));
        }
        Ok(())
    }
}

impl MockClient {
    /// The bytes of a task image, `None` when the demo does not hold it.
    pub(super) fn task_file(&self, task: &TaskId, file: &str) -> Option<Vec<u8>> {
        self.lock()
            .files_of(task)
            .find(|f| f.file == file)
            .map(|f| f.bytes.clone())
    }
}

impl TaskAttachmentClient for MockClient {
    fn task_attachments(
        &self,
        _project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<TaskAttachment>> {
        let s = self.lock();
        let text = s.description_of(task);
        Ok(s.files_of(task)
            .map(|f| TaskAttachment {
                id: format!("{task}/{}", f.file),
                file: f.file.clone(),
                media_type: f.media_type.clone(),
                size: f.bytes.len() as u64,
                path: format!("{}{}", description::ATTACHMENTS_DIR, f.file),
                referenced: description::is_referenced(&text, &f.file),
            })
            .collect())
    }

    fn upload_task_attachment(
        &self,
        _project: &ProjectId,
        task: &TaskId,
        name: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> ClientResult<UploadedAttachment> {
        // A demo upload takes a moment, as a real one does.
        std::thread::sleep(std::time::Duration::from_millis(400));
        let mut s = self.lock();
        s.check_open(task)?;
        let wanted = crate::facts::image_media_type(name);
        if (media_type.starts_with("image/") || wanted.is_some()) && wanted != Some(media_type) {
            return Err(ClientError::Api {
                code: "invalid_attachment_name".into(),
                message: format!("{media_type} is not accepted"),
            });
        }
        if bytes.len() > MAX_ATTACHMENT_BYTES {
            return Err(ClientError::Api {
                code: "attachment_too_large".into(),
                message: "over 20 MiB".into(),
            });
        }
        if s.files_of(task).any(|f| f.file == name) {
            return Err(ClientError::Api {
                code: "attachment_exists".into(),
                message: format!("{name} already exists"),
            });
        }
        let size = bytes.len() as u64;
        s.task_files.push((
            task.clone(),
            MockFile {
                file: name.into(),
                media_type: media_type.into(),
                bytes,
            },
        ));
        s.changed();
        Ok(UploadedAttachment {
            id: format!("{task}/{name}"),
            file: name.into(),
            media_type: media_type.into(),
            size,
            path: format!("{}{name}", description::ATTACHMENTS_DIR),
        })
    }

    fn delete_task_attachment(
        &self,
        _project: &ProjectId,
        task: &TaskId,
        file: &str,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        s.check_open(task)?;
        let before = s.task_files.len();
        s.task_files.retain(|(t, f)| !(t == task && f.file == file));
        if s.task_files.len() == before {
            return Err(ClientError::NotFound(file.into()));
        }
        s.changed();
        Ok(())
    }

    fn set_task_description(
        &self,
        _project: &ProjectId,
        task: &TaskId,
        description: &str,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        s.check_open(task)?;
        let criteria = s
            .details
            .get(task)
            .map(|(_, c)| c.clone())
            .unwrap_or_else(|| {
                vec![
                    "les tests existants passent".into(),
                    "le comportement est couvert par un test".into(),
                ]
            });
        s.details
            .insert(task.clone(), (description.to_owned(), criteria));
        s.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> (ProjectId, TaskId) {
        (ProjectId::from("honeypot"), TaskId::from(DESCRIBED))
    }

    #[test]
    fn the_demo_lists_its_images_with_their_references() {
        let client = MockClient::new();
        let (project, task) = ids();
        let list = client.task_attachments(&project, &task).unwrap();
        let files: Vec<_> = list
            .iter()
            .map(|a| (a.file.as_str(), a.referenced))
            .collect();
        assert_eq!(
            files,
            vec![
                ("capture-1.png", true),
                ("capture-2.png", true),
                ("capture-3.png", false)
            ]
        );
        let bytes = client
            .attachment(&AttachmentSource::Task(project, task), "capture-1.png")
            .unwrap();
        assert_eq!(&bytes[..4], &[0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn uploads_refuse_a_taken_name_and_a_wrong_type() {
        let client = MockClient::new();
        let (project, task) = ids();
        let taken =
            client.upload_task_attachment(&project, &task, "capture-1.png", "image/png", vec![1]);
        assert!(matches!(taken, Err(ClientError::Api { code, .. }) if code == "attachment_exists"));
        let svg = client.upload_task_attachment(&project, &task, "a.svg", "image/svg+xml", vec![1]);
        assert!(
            matches!(svg, Err(ClientError::Api { code, .. }) if code == "invalid_attachment_name")
        );
        let ok = client
            .upload_task_attachment(&project, &task, "capture-4.png", "image/png", vec![1, 2])
            .unwrap();
        assert_eq!(ok.path, "attachments/capture-4.png");
        client
            .delete_task_attachment(&project, &task, "capture-4.png")
            .unwrap();
        client
            .set_task_description(&project, &task, "plus rien")
            .unwrap();
        assert!(
            client
                .task_attachments(&project, &task)
                .unwrap()
                .iter()
                .all(|a| !a.referenced)
        );
    }
}
