//! Another harness, model or effort than those of the profile, chosen by the agent that
//! creates the new one.

use honeypot_config::model::Effort;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::{HarnessKind, RunsOn};

use crate::turns::is_model_name;

use super::{Crew, Grant};

/// Puts `wanted` on `agent`, whose rights `grant` will then narrow. `Err` says why not, to the
/// agent that asked.
pub(crate) fn apply(
    wanted: &RunsOn,
    agent: &mut ResolvedAgent,
    crew: &Crew,
    grant: Option<&Grant>,
) -> Result<(), String> {
    if wanted.is_empty() {
        return Ok(());
    }
    if crew.recipe && !crew.planned {
        return Err(
            "the recipe of this step chooses what its agents run on: leave out `harness`, \
             `model` and `effort`"
                .to_owned(),
        );
    }
    if let Some(model) = wanted.model.as_deref().filter(|m| !is_model_name(m)) {
        return Err(format!("{model:?} is not the name of a model"));
    }
    let effort = match &wanted.effort {
        Some(effort) => Some(Effort::new(effort).map_err(|e| e.to_string())?),
        None => None,
    };
    if let Some(harness) = wanted.harness.filter(|h| *h != agent.harness) {
        if harness == HarnessKind::Acp {
            return Err(
                "an `acp` agent needs the command that starts it: use a profile that has one"
                    .to_owned(),
            );
        }
        // The names of the tools belong to a harness: the limits would mean nothing there.
        let limited = !agent.tools.is_empty()
            || grant.is_some_and(|g| g.harness != harness && !g.tools.is_empty());
        if limited {
            return Err(format!(
                "the tools of this agent are limited for another harness than `{harness}`: use a \
                 profile made for `{harness}`"
            ));
        }
        agent.harness = harness;
        agent.command = None;
        agent.model = None;
        agent.effort = None;
        agent.fallback = None;
    }
    if crew.planned && wanted.harness.is_some() {
        // The human chose the whole of it: nothing named is the default of the harness.
        agent.model = None;
        agent.effort = None;
    }
    if let Some(model) = &wanted.model {
        agent.model = Some(model.clone());
    }
    if effort.is_some() {
        agent.effort = effort;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use honeypot_config::model::{PermissionPolicy, ToolSelection};

    use super::*;

    fn dev() -> ResolvedAgent {
        ResolvedAgent {
            name: "dev".into(),
            harness: HarnessKind::Claude,
            command: None,
            model: Some("opus".into()),
            effort: Some(Effort::new("high").unwrap()),
            instructions: Some("You are a developer.".into()),
            skills: Vec::new(),
            skill_dirs: Default::default(),
            tools: ToolSelection::default(),
            permissions: PermissionPolicy::default(),
            mcp_servers: Vec::new(),
            user_settings: true,
            fallback: Some(Box::new(ResolvedAgent {
                fallback: None,
                ..bare()
            })),
        }
    }

    fn bare() -> ResolvedAgent {
        ResolvedAgent {
            name: "spare".into(),
            harness: HarnessKind::Claude,
            command: None,
            model: None,
            effort: None,
            instructions: None,
            skills: Vec::new(),
            skill_dirs: Default::default(),
            tools: ToolSelection::default(),
            permissions: PermissionPolicy::default(),
            mcp_servers: Vec::new(),
            user_settings: true,
            fallback: None,
        }
    }

    fn on(harness: Option<HarnessKind>, model: Option<&str>) -> RunsOn {
        RunsOn {
            harness,
            model: model.map(str::to_owned),
            effort: None,
        }
    }

    #[test]
    fn another_harness_forgets_what_the_profile_says_of_the_first() {
        let mut agent = dev();
        let wanted = on(Some(HarnessKind::Codex), Some("gpt-6"));
        apply(&wanted, &mut agent, &Crew::default(), None).unwrap();
        assert_eq!(agent.harness, HarnessKind::Codex);
        assert_eq!(agent.model.as_deref(), Some("gpt-6"));
        assert_eq!((agent.effort, agent.fallback), (None, None));
        assert_eq!(agent.instructions, dev().instructions);

        // Without a model, that of the harness, never `opus`.
        let mut agent = dev();
        let wanted = on(Some(HarnessKind::Codex), None);
        apply(&wanted, &mut agent, &Crew::default(), None).unwrap();
        assert_eq!(agent.model, None);
    }

    #[test]
    fn another_model_keeps_the_rest_of_the_profile() {
        let mut agent = dev();
        let wanted = on(Some(HarnessKind::Claude), Some("sonnet"));
        apply(&wanted, &mut agent, &Crew::default(), None).unwrap();
        assert_eq!(agent.model.as_deref(), Some("sonnet"));
        assert_eq!(
            (agent.effort, agent.fallback),
            (dev().effort, dev().fallback)
        );
    }

    #[test]
    fn a_seat_on_the_default_model_leaves_the_one_of_the_profile() {
        let crew = Crew {
            recipe: true,
            planned: true,
            ..Crew::default()
        };
        let mut agent = dev();
        apply(
            &on(Some(HarnessKind::Claude), None),
            &mut agent,
            &crew,
            None,
        )
        .unwrap();
        assert_eq!((agent.model, agent.effort), (None, None));
    }

    #[test]
    fn limits_on_the_tools_are_never_lost() {
        let limits = ToolSelection {
            allow: Some(vec!["Read".into()]),
            deny: None,
        };
        let codex = on(Some(HarnessKind::Codex), None);

        let mut own = ResolvedAgent {
            tools: limits.clone(),
            ..dev()
        };
        assert!(apply(&codex, &mut own, &Crew::default(), None).is_err());
        assert_eq!(own.harness, HarnessKind::Claude);

        let parent = Grant::of(&own);
        assert!(apply(&codex, &mut dev(), &Crew::default(), Some(&parent)).is_err());
        // They hold by themselves on the same harness.
        let parent = Grant {
            harness: HarnessKind::Codex,
            ..parent
        };
        assert!(apply(&codex, &mut dev(), &Crew::default(), Some(&parent)).is_ok());
    }

    #[test]
    fn a_recipe_an_unknown_effort_and_acp_are_refused() {
        let recipe = Crew {
            recipe: true,
            ..Crew::default()
        };
        let sonnet = on(None, Some("sonnet"));
        assert!(apply(&sonnet, &mut dev(), &recipe, None).is_err());
        assert!(apply(&RunsOn::default(), &mut dev(), &recipe, None).is_ok());

        let effort = RunsOn {
            effort: Some("Very high".into()),
            ..RunsOn::default()
        };
        assert!(apply(&effort, &mut dev(), &Crew::default(), None).is_err());
        let option = on(None, Some("--yolo"));
        assert!(apply(&option, &mut dev(), &Crew::default(), None).is_err());
        let acp = on(Some(HarnessKind::Acp), None);
        assert!(apply(&acp, &mut dev(), &Crew::default(), None).is_err());
    }
}
