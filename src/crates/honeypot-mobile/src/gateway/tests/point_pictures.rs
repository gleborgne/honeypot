//! The photos of a point: what is taken, what is refused, and that nothing stays behind a note
//! that did not happen.

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use honeypot_client::task_attachments::TaskAttachmentClient;

use super::*;

const POINTS: &str = "/api/tasks/t-mails/points";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

fn photo(bytes: &[u8]) -> Value {
    json!({ "name": "p.png", "media_type": "image/png", "data": BASE64_STANDARD.encode(bytes) })
}

/// The files written for points on a task.
fn files(site: &Site, task: &str) -> Vec<String> {
    let all = site.client.task_attachments(&"p".into(), &task.into());
    let all = all.expect("attachments").into_iter().map(|a| a.file);
    all.filter(|file| file.starts_with("hp-point-")).collect()
}

async fn note(site: &Site, pass: &str, key: &str, text: &str, images: Vec<Value>) -> Reply {
    let body = json!({ "key": key, "text": text, "images": images });
    site.write(POINTS, pass, body).await
}

async fn page(site: &Site, pass: &str, path: &str) -> Value {
    site.read(path, pass).await.json()
}

/// The id of the first point of a group of the list.
async fn first_of(site: &Site, pass: &str, mark: &str) -> u64 {
    let list = page(site, pass, POINTS).await;
    let groups = list["groups"].as_array().expect("groups");
    let group = groups.iter().find(|group| group["mark"] == mark);
    group.expect("a group")["rows"][0]["key"]["id"]
        .as_u64()
        .expect("an id")
}

#[tokio::test]
async fn a_point_shows_its_photos_apart_from_its_words() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let done = note(&site, &pass, "n", "Look", vec![photo(PNG), photo(PNG)]).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json());
    let id = done.json()["undo"]["call"]["id"].as_u64().expect("an id");
    let view = page(&site, &pass, &format!("{POINTS}/{id}")).await;
    // The title says it: nothing is said twice.
    assert_eq!(
        (&view["title"], &view["text"]),
        (&"Look".into(), &"".into()),
        "{view}"
    );
    assert_eq!(view["edit"]["text"], "Look", "{view}");
    assert_eq!(view["pictures"].as_array().map(Vec::len), Some(2), "{view}");
    let url = view["pictures"][0]["url"].as_str().expect("a url");
    assert_eq!(site.read(url, &pass).await.body, PNG);
    // The same picture is not one of another task.
    let other = url.replace("/t-mails/", "/t-vague/");
    assert_eq!(site.read(&other, &pass).await.status, StatusCode::NOT_FOUND);

    // A photo says enough, and the same send twice writes it once.
    let before = files(&site, "t-mails").len();
    let first = note(&site, &pass, "a", "", vec![photo(PNG)]).await;
    let again = note(&site, &pass, "a", "", vec![photo(PNG)]).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.json());
    assert_eq!(again.json(), first.json());
    assert_eq!(files(&site, "t-mails").len(), before + 1);
}

#[tokio::test]
async fn a_wrong_heavy_or_fifth_photo_writes_nothing() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let mut heavy = PNG.to_vec();
    heavy.resize(5 * 1024 * 1024 + 1, 0);
    for (key, images, expected) in [
        (
            "type",
            vec![photo(b"<svg></svg>")],
            refused(400, "bad_image"),
        ),
        (
            "second",
            vec![photo(PNG), photo(b"%PDF-1.7")],
            refused(400, "bad_image"),
        ),
        (
            "heavy",
            vec![photo(&heavy)],
            refused(413, "image_too_large"),
        ),
        ("five", vec![photo(PNG); 5], refused(400, "too_many_images")),
    ] {
        let refusal = note(&site, &pass, key, "Look", images).await.refusal();
        assert_eq!(refusal, expected, "{key}");
    }
    assert!(files(&site, "t-mails").is_empty());
}

#[tokio::test]
async fn a_send_cut_half_way_notes_nothing() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let before = page(&site, &pass, POINTS).await;
    let body = json!({ "key": "c", "text": "Look", "images": [photo(PNG)] }).to_string();
    let mut request = post(LAN, POINTS, &pass, &json!({}));
    *request.body_mut() = Body::from(body[..body.len() / 2].to_owned());
    let reply = send(&site.lan, request).await;
    assert!(reply.status.is_client_error(), "{}", reply.json());
    assert_eq!(page(&site, &pass, POINTS).await, before);
    assert!(files(&site, "t-mails").is_empty());
}

#[tokio::test]
async fn the_note_of_a_point_to_do_again_keeps_drops_and_adds_photos() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let id = first_of(&site, &pass, "to_check").await;
    let path = format!("{POINTS}/{id}");
    let judge = format!("{path}/judge");
    let good = json!({ "key": "g", "good": true, "images": [photo(PNG)] });
    let refusal = site.write(&judge, &pass, good).await.refusal();
    assert_eq!(refusal, refused(400, "bad_request"));
    let unknown = json!({ "key": "u", "good": false, "keep": ["hp-point-elsewhere.png"] });
    let refusal = site.write(&judge, &pass, unknown).await.refusal();
    assert_eq!(refusal, refused(404, "not_found"));

    let redo = json!({ "key": "r", "good": false, "note": "Not yet",
        "images": [photo(PNG), photo(PNG)] });
    let done = site.write(&judge, &pass, redo).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json());
    let view = page(&site, &pass, &path).await;
    let rounds = view["rounds"].as_array().expect("rounds");
    let opinion = &rounds.last().expect("a round")["opinion"];
    assert_eq!(opinion["note"], "Not yet", "{view}");
    let kept = opinion["pictures"][1]["file"].clone();
    assert_eq!(view["redo"]["pictures"][1]["file"], kept, "{view}");

    // Kept and added count together.
    let many = json!({ "key": "m", "good": false, "images": vec![photo(PNG); 3] });
    let refusal = site.write(&judge, &pass, many).await.refusal();
    assert_eq!(refusal, refused(400, "too_many_images"));
    assert_eq!(files(&site, "t-mails").len(), 2);

    let fewer = json!({ "key": "f", "good": false, "note": "Still not", "keep": [kept] });
    let done = site.write(&judge, &pass, fewer).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json());
    let view = page(&site, &pass, &path).await;
    assert_eq!(view["redo"]["text"], "Still not", "{view}");
    assert_eq!(view["redo"]["pictures"].as_array().map(Vec::len), Some(1));
    assert_eq!(view["redo"]["pictures"][0]["file"], kept, "{view}");
}

#[tokio::test]
async fn the_photo_of_a_private_point_leaves_with_it_unless_it_was_shared() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let private = "/api/tasks/t-mails/private-points";
    let kept =
        |key: &str| json!({ "key": key, "text": "Mine", "private": true, "images": [photo(PNG)] });

    let noted = site.write(POINTS, &pass, kept("a")).await.json();
    let id = noted["undo"]["call"]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    assert_eq!(files(&site, "t-mails").len(), 1);
    // A change of the words leaves the photo; taking it off deletes its file.
    let edit = format!("{private}/{id}/edit");
    site.write(&edit, &pass, json!({ "text": "Still mine" }))
        .await;
    let view = page(&site, &pass, &format!("{private}/{id}")).await;
    assert_eq!(view["pictures"].as_array().map(Vec::len), Some(1), "{view}");
    let done = site
        .write(&edit, &pass, json!({ "text": "No photo", "keep": [] }))
        .await;
    assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.json());
    assert!(files(&site, "t-mails").is_empty());

    let noted = site.write(POINTS, &pass, kept("b")).await.json();
    let call = noted["undo"]["call"].clone();
    let undone = site.write(&format!("{POINTS}/undo"), &pass, call).await;
    assert_eq!(undone.status, StatusCode::NO_CONTENT, "{}", undone.json());
    assert!(files(&site, "t-mails").is_empty());

    let noted = site.write(POINTS, &pass, kept("c")).await.json();
    let id = noted["undo"]["call"]["id"].as_str().expect("an id");
    let share = format!("{private}/{id}/share");
    let shared = site.write(&share, &pass, json!({ "key": "s" })).await;
    assert_eq!(shared.status, StatusCode::OK, "{}", shared.json());
    assert_eq!(files(&site, "t-mails").len(), 1);
}
