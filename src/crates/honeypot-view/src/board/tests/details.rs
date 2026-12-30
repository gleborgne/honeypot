//! Around the sentence: the chips, the preview, the head of the task, the service that is cut.

use honeypot_client::{CirclesCause, DecisionBody};
use honeypot_core::ExecutionStatus;
use honeypot_core::projection::{
    Activity, FactKind, NextPoint, OpenQuestions, PlanKind, WaitReason,
};
use jiff::SignedDuration;

use super::sample::*;
use super::*;

fn chip_texts(one: &One) -> [Vec<String>; 2] {
    one.both(|row, scene| {
        let said = sentence(row, scene).kind;
        let chips = chips(row, scene, said);
        chips.into_iter().map(|c| c.text).collect()
    })
}

/// Two agents at work, a question, points, a plan of each.
fn busy() -> One {
    let mut one = One::running().asks(question("Garder l'ancien raccourci ?"));
    let glance = one.glance();
    glance.agents.push(agent("lot-2", "Lot 2"));
    glance.said = Some(said("Le menu arrive.", 1));
    glance.action = Some(action("Edit", Activity::Editing, "src/menu.tsx", 2));
    glance.agents[0].action = glance.action.clone();
    (glance.points.todo, glance.points.to_check) = (4, 1);
    glance.points.next = vec![
        NextPoint {
            id: 7,
            number: 13,
            text: "Le contraste".into(),
        },
        NextPoint {
            id: 9,
            number: 15,
            text: "Les pages :".into(),
        },
    ];
    glance.files = Some(files(9, true));
    glance.plans = vec![plan(PlanKind::Plan, 1, 3), plan(PlanKind::Audit, 4, 9)];
    glance.plans[0].current = Some("Lecteur d'écran".into());
    one
}

#[test]
fn the_chips_start_with_what_asks_for_something() {
    let [fr, en] = chip_texts(&busy());
    assert_eq!(
        fr,
        [
            "1 à décider",
            "4 points à faire",
            "1 point à vérifier",
            "Modifie menu.tsx, 2 min",
            "9 fichiers",
            "2 au travail",
            "Audit : 4 traités sur 9",
        ]
    );
    assert_eq!(
        en,
        [
            "1 to decide",
            "4 points to do",
            "1 point to review",
            "Changes menu.tsx, 2 min",
            "9 files",
            "2 at work",
            "Audit: 4 of 9 handled",
        ]
    );
}

#[test]
fn no_chip_repeats_the_sentence() {
    let mut one = busy();
    one.glance().said = None;
    one.inbox.clear();
    assert_eq!(one.say().kind, SayKind::Action);
    let [fr, _] = chip_texts(&one);
    assert!(!fr.iter().any(|c| c.starts_with("Modifie")), "{fr:?}");
    let mut left = busy();
    left.inbox.clear();
    let left = left.idle(ExecutionStatus::Interrupted);
    assert_eq!(left.say().kind, SayKind::Wait);
    let [fr, _] = chip_texts(&left);
    assert_eq!(fr[0], "1 point à vérifier");
}

#[test]
fn files_not_counted_with_git_are_at_least() {
    let text = |count, exact| {
        let mut one = One::running();
        one.glance().plans = vec![plan(PlanKind::Plan, 1, 3)];
        one.glance().files = Some(files(count, exact));
        let [fr, en] = chip_texts(&one);
        (fr.first().cloned(), en.first().cloned())
    };
    let some = |fr: &str, en: &str| (Some(fr.to_owned()), Some(en.to_owned()));
    assert_eq!(text(1, true), some("1 fichier", "1 file"));
    assert_eq!(
        text(6, false),
        some("Au moins 6 fichiers", "At least 6 files")
    );
    assert_eq!(
        text(0, true),
        some("Aucun fichier modifié", "No file changed")
    );
    // Nothing written as far as the agents say: that proves nothing.
    assert_eq!(text(0, false), (None, None));
}

#[test]
fn a_finished_task_shows_its_result() {
    let mut one = One::running().idle(ExecutionStatus::Succeeded);
    one.glance().files = Some(files(5, true));
    one.glance().tests = Some(passed(1, 3));
    let [fr, en] = chip_texts(&one);
    assert_eq!(fr, ["5 fichiers", "1 test réussi"]);
    assert_eq!(en, ["5 files", "1 test passed"]);
    one.glance().tests.as_mut().unwrap().changes_since = 1;
    assert!(chip_texts(&one)[0][0].contains("À revérifier"));
    assert!(chip_texts(&one)[1][0].contains("Recheck needed"));
}

#[test]
fn the_preview_tells_each_agent_the_points_and_the_facts() {
    let mut one = busy();
    let glance = one.glance();
    glance
        .agents
        .insert(0, waits("chief", "Chef", WaitReason::Children));
    glance.agents[0].wait_for = vec!["dev".into(), "lot-2".into()];
    glance
        .agents
        .push(waits("lot-3", "Lot 3", WaitReason::Human));
    glance.more_agents = 3;
    glance.tests = Some(passed(212, 24));
    glance.tests.as_mut().unwrap().changes_since = 3;
    glance.facts = vec![
        fact(FactKind::TestsPassed { count: Some(212) }, 24),
        fact(
            FactKind::DocumentPublished {
                name: "summary".into(),
                title: "Résumé".into(),
            },
            40,
        ),
        fact(FactKind::Unknown, 50),
        fact(
            FactKind::StepDone {
                text: "Lire".into(),
            },
            24 * 60,
        ),
    ];
    let [fr, en] = one.both(preview);
    let agents = |p: &Preview| p.agents.iter().map(|a| a.text.clone()).collect::<Vec<_>>();
    assert_eq!(
        agents(&fr),
        [
            "Chef attend Dev et Lot 2",
            "Dev modifie menu.tsx",
            "Lot 2 travaille",
            "Lot 3 attend ta réponse"
        ]
    );
    assert_eq!(
        agents(&en),
        [
            "Chef waits for Dev and Lot 2",
            "Dev changes menu.tsx",
            "Lot 2 works",
            "Lot 3 waits for your answer"
        ]
    );
    let working: Vec<bool> = fr.agents.iter().map(|a| a.working).collect();
    assert_eq!(working, [false, true, true, false]);
    assert_eq!(fr.agents[1].since.as_deref(), Some("2 min"));
    assert!(fr.more_agents.is_some());

    let led = |led: &Option<Led>| {
        let led = led.clone().unwrap();
        (led.lead, led.text)
    };
    assert_eq!(
        led(&fr.current),
        ("En cours :".to_owned(), "Lecteur d'écran".to_owned())
    );
    assert_eq!(
        led(&fr.to_decide),
        ("À décider :".into(), "Garder l'ancien raccourci ?".into())
    );
    assert_eq!(
        led(&fr.points),
        (
            "Points à faire :".into(),
            "13. Le contraste. 15. Les pages. et 2 autres".into()
        )
    );
    assert!(fr.quote.as_ref().unwrap().text.contains("Le menu arrive"));

    let facts = |p: &Preview| p.facts.iter().map(|f| f.text.clone()).collect::<Vec<_>>();
    assert_eq!(facts(&fr), ["212 tests réussis", "Résumé", "Lire"]);
    assert_eq!(facts(&en), ["212 tests passed", "Résumé", "Lire"]);
    assert_eq!(fr.facts[0].note.as_deref(), Some("3 modifications depuis"));
    assert_eq!(en.facts[0].note.as_deref(), Some("3 changes since"));
    let signs: Vec<_> = fr.facts.iter().map(|f| f.sign).collect();
    assert_eq!(
        signs,
        [FactSign::TestsPassed, FactSign::Document, FactSign::Done]
    );
    assert_eq!(
        (fr.facts[0].when.as_str(), en.facts[0].when.as_str()),
        ("11 h 36", "11:36")
    );
    assert_eq!(fr.facts[1].document.as_deref(), Some("summary"));
    assert!(fr.facts[2].when.starts_with("hier"), "{}", fr.facts[2].when);
}

#[test]
fn the_words_of_an_agent_for_its_command_stay_its_own() {
    let mut one = busy();
    let action = one.glance().agents[0].action.as_mut().unwrap();
    action.purpose = Some("Compter les écrans".into());
    let lines = one.both(|row, scene| preview(row, scene).agents[0].clone());
    assert_eq!(
        lines.each_ref().map(|line| line.text.as_str()),
        ["Dev : Compter les écrans", "Dev: Compter les écrans"]
    );
    assert_eq!(
        lines.each_ref().map(AgentLine::after_name),
        [" : Compter les écrans", ": Compter les écrans"]
    );
}

#[test]
fn the_title_of_a_request_says_whether_it_stops_the_work() {
    let head = |one: &One| one.both(|row, _| request_head(row).unwrap());
    let [fr, en] = head(&busy());
    assert_eq!((fr.title.as_str(), fr.mood), ("À décider", Mood::Plain));
    assert_eq!(fr.detail, "Ne bloque pas le travail");
    assert_eq!(en.detail, "Does not hold up the work");
    let mut held = busy();
    held.glance().agents.clear();
    held.task.agents = 0;
    let [fr, en] = head(&held);
    assert_eq!((fr.title.as_str(), fr.mood), ("À toi", Mood::Yours));
    assert_eq!(fr.detail, "Rien n'avance sans ta réponse");
    assert_eq!(
        (en.title.as_str(), en.detail.as_str()),
        ("Your turn", "Nothing moves without your answer")
    );
    assert_eq!(One::running().on(|row, _| request_head(row)), None);
}

#[test]
fn beside_the_count_where_the_task_stands() {
    let standing = |one: &One| one.both(|row, scene| standing(row, scene).unwrap_or_default());
    assert_eq!(
        standing(&busy()),
        ["Lecteur d'écran en cours", "Lecteur d'écran in progress"]
    );
    let mut stopped = One::running().idle(ExecutionStatus::Interrupted);
    stopped.task.updated_at = ago(24 * 60);
    assert_eq!(
        standing(&stopped),
        ["arrêtée hier à 12 h 00", "stopped yesterday at 12:00"]
    );
    let over = One::running().idle(ExecutionStatus::Succeeded);
    assert_eq!(standing(&over), ["Finie", "Finished"]);
    assert_eq!(standing(&One::running()), ["", ""]);
}

#[test]
fn a_cut_service_keeps_the_last_state_and_its_hour() {
    let one = busy();
    let known = KnownState { at: one.now };
    let later = one.now + SignedDuration::from_mins(90);
    let bands = both(|| known.band(later));
    assert_eq!(
        bands,
        [
            "HoneyPot ne répond plus. Tu vois le dernier état connu, à 12 h 00.",
            "HoneyPot no longer answers. You see the last known state, at 12:00."
        ]
    );
    assert_eq!(both(|| known.hour(later)), ["à 12 h 00", "at 12:00"]);
    // The scene keeps the hour of that state: "1 min ago" does not grow into a lie.
    let who = one.both(|row, scene| {
        assert_eq!(scene.now, known.at);
        preview(row, scene).quote.unwrap().quoted.unwrap().words
    });
    assert_eq!(who, ["Dev, il y a 1 min", "Dev, 1 min ago"]);
    for text in both(|| {
        [
            KnownState::hint(),
            KnownState::short(),
            KnownState::refused(),
        ]
    }) {
        assert!(text.iter().all(|t| !t.starts_with("ui.")), "{text:?}");
    }
}

#[test]
fn an_agent_says_the_same_words_under_its_name() {
    let mut one = busy();
    one.glance()
        .agents
        .insert(0, waits("chief", "Chef", WaitReason::Children));
    one.glance().agents[0].wait_for = vec!["dev".into()];
    let mut one = one.asks(circles(CirclesCause::SameCheck, 4, "lit un ticket"));
    let alert = one.inbox.last_mut().unwrap();
    alert.execution = "x-1".into();
    if let DecisionBody::StuckAlert { agent, .. } = &mut alert.body {
        *agent = Some("dev".into());
    }
    let words = |one: &One| {
        let told = one.both(agent_words);
        told.map(|agents| agents.into_iter().map(|a| a.words).collect::<Vec<_>>())
    };
    let some = |text: &str| Some(text.to_owned());
    // The third one works: at what is not known, so nothing is said.
    assert_eq!(
        words(&one),
        [
            [some("Attend Dev"), some("Modifie menu.tsx"), None],
            [some("Waits for Dev"), some("Changes menu.tsx"), None],
        ]
    );
    let told = one.on(agent_words);
    let circles: Vec<bool> = told.iter().map(|a| a.circles).collect();
    assert_eq!(circles, [false, true, false]);
    assert_eq!(told[1].since.as_deref(), Some("2 min"));
    assert_eq!((told[0].working, told[1].working), (false, true));
}

/// Title, then what is beside the bar.
fn heads(one: &One) -> [[String; 2]; 2] {
    one.both(|row, scene| {
        let head = task_head(row, scene);
        [head.title, head.beside.unwrap_or_default()]
    })
}

#[test]
fn the_head_never_pairs_a_count_with_another_plans_step() {
    let mut one = One::running();
    let mut other = plan(PlanKind::Agent, 1, 2);
    other.current = Some("Launch".into());
    let mut primary = plan(PlanKind::Agent, 3, 5);
    primary.current = None;
    one.glance().plans = vec![primary, other];
    let head = one.on(task_head);
    assert_eq!(head.measure.unwrap().segments.len(), 5);
    assert_eq!(head.beside, None);
}

#[test]
fn the_head_of_a_task_says_where_it_stands() {
    let mut works = busy();
    works.glance().plans.truncate(1);
    works.glance().plans[0].added = 2;
    let expected = [
        ["1 fait sur 3", "Lecteur d'écran en cours"],
        ["1 of 3 done", "Lecteur d'écran in progress"],
    ];
    assert_eq!(heads(&works), expected);
    let added = works.both(|row, scene| task_head(row, scene).added.unwrap());
    assert_eq!(added, ["+2 étapes", "+2 steps"]);

    // Nobody works until the human answers.
    let mut held = works;
    held.glance().agents = vec![waits("dev", "Dev", WaitReason::Human)];
    held.glance().agents[0].since = Some(ago(24 * 60));
    let expected = [
        ["Attend ta réponse", "1 fait sur 3, arrêtée hier à 12 h 00"],
        [
            "Waits for your answer",
            "1 of 3 done, stopped yesterday at 12:00",
        ],
    ];
    assert_eq!(heads(&held), expected);
    assert_eq!(held.on(|row, scene| task_head(row, scene).added), None);

    held.inbox.clear();
    let mut stopped = held.idle(ExecutionStatus::Interrupted);
    stopped.task.updated_at = ago(24 * 60);
    assert_eq!(
        heads(&stopped)[0],
        ["Arrêtée hier à 12 h 00", "1 fait sur 3"]
    );
    let failed = stopped.idle(ExecutionStatus::Failed);
    assert_eq!(
        heads(&failed)[0],
        ["A échoué hier à 12 h 00", "1 fait sur 3"]
    );
    let over = failed.idle(ExecutionStatus::Succeeded);
    assert_eq!(heads(&over)[1], ["Finished", "1 of 3 done"]);
}

#[test]
fn the_head_has_words_when_no_plan_is_known() {
    let works = One::running();
    assert_eq!(heads(&works)[0], ["En cours", "Aucun plan annoncé"]);
    let quota = One::running().idle(ExecutionStatus::PausedQuota);
    assert_eq!(heads(&quota)[0], ["Le crédit est épuisé", ""]);
    let over = One::running().idle(ExecutionStatus::Succeeded);
    assert_eq!(heads(&over)[0], ["Finie", ""]);
}

#[test]
fn the_open_task_gives_its_hour() {
    let mut held = One::running().asks(question("Quelle heure ?"));
    held.glance().agents.clear();
    held.task.agents = 0;
    let moments = |one: &One| one.both(|row, scene| moment(row, scene).unwrap_or_default());
    assert_eq!(moments(&held), ["depuis 11 h 57", "since 11:57"]);
    held.inbox[0].minutes_ago = 24 * 60;
    assert_eq!(moments(&held)[0], "depuis hier, 12 h 00");
    assert_eq!(moments(&One::running())[0], "", "it works");
    let mut over = One::running().idle(ExecutionStatus::Succeeded);
    over.task.updated_at = ago(24 * 60);
    assert_eq!(moments(&over)[0], "Finie hier à 12 h 00");
}

#[test]
fn the_questions_of_the_documents_count_and_hold_nothing() {
    let asks = |one: &mut One| {
        one.glance().questions = OpenQuestions {
            count: 2,
            first: Some("**Quel** temps ?".into()),
        }
    };
    // Alone: a chip, the first one in the preview, and the task stays where it was.
    let mut one = One::running();
    asks(&mut one);
    let [fr, en] = chip_texts(&one);
    assert_eq!(
        (fr[0].as_str(), en[0].as_str()),
        ("2 à décider", "2 to decide")
    );
    let [shown, _] = one.both(preview);
    assert_eq!(shown.to_decide.unwrap().text, "Quel temps ?");
    assert_eq!(one.on(|row, _| row.group), Group::Moving);
    // With a request, that comes first.
    let mut one = busy();
    asks(&mut one);
    assert_eq!(chip_texts(&one)[0][0], "3 à décider");
    let [shown, _] = one.both(preview);
    assert_eq!(shown.to_decide.unwrap().text, "Garder l'ancien raccourci ?");
    // Held: the card shows the request, and counts the others.
    let mut held = One::running()
        .asks(question("Garder ?"))
        .idle(ExecutionStatus::WaitingAnswer);
    asks(&mut held);
    let kinds = held.on(|row, scene| chips(row, scene, sentence(row, scene).kind));
    assert!(kinds.iter().all(|chip| chip.kind != ChipKind::ToDecide));
    assert_eq!(held.on(|row, _| row.others_to_decide()), 2);
}

#[test]
fn a_point_is_told_in_plain_text() {
    let mut one = busy();
    one.glance().points.next[0].text = "**Le `menu`** est lent".into();
    one.glance().facts = vec![fact(
        FactKind::PointDone {
            number: 3,
            text: "**trop lourd** : la pa".into(),
        },
        1,
    )];
    let [shown, _] = one.both(preview);
    let points = shown.points.unwrap().text;
    assert!(points.starts_with("13. Le menu est lent."), "{points}");
    let [(_, done), _] = one.both(|row, _| last_result(&row.task.glance).unwrap());
    assert!(done.text.ends_with("trop lourd : la pa."), "{done:?}");
}

#[test]
fn agents_the_list_leaves_out_are_not_forgotten_in_the_count() {
    let mut one = One::running();
    let names = ["dev-1", "dev-2", "dev-3"];
    one.glance().agents = names.map(|id| agent(id, id)).to_vec();
    let told = |one: &One| {
        let [fr, _] = one.both(|row, scene| {
            let chips = chips(row, scene, SayKind::Said);
            let chip = chips.into_iter().find(|chip| chip.kind == ChipKind::AtWork);
            chip.map(|chip| chip.text)
        });
        fr.unwrap()
    };
    assert_eq!(told(&one), "3 au travail");
    one.glance().more_agents = 9;
    assert_eq!(told(&one), "Au moins 3 au travail");
    // The last one listed waits: those left out work no more.
    one.glance()
        .agents
        .push(waits("dev-4", "dev-4", WaitReason::Quota));
    assert_eq!(told(&one), "3 au travail");
}
