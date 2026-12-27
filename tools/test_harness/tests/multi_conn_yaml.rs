//! Sanity test for the multi-connection YAML parsing surface.

use test_harness::action::{Action, Script, DEFAULT_ACTOR_ID};

#[test]
fn multi_conn_demo_parses_as_multi_actor() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/cases/multi_conn/01_party_invite_real.yaml"
    );
    let src = std::fs::read_to_string(path).expect("read demo yaml");
    let script = Script::from_yaml(&src).expect("parse demo yaml");
    assert!(script.is_multi_actor(), "demo must declare actors");
    assert_eq!(script.actors.len(), 2, "demo must have 2 actors");
    assert_eq!(script.actors[0].id, "leader");
    assert_eq!(script.actors[1].id, "invitee");

    // First step is a `wait` — no actor, but resolves to "leader" (first).
    let wait_step = &script.actions[0];
    assert!(matches!(wait_step.action, Action::Wait { .. }));
    assert_eq!(script.resolve_actor(wait_step), "leader");

    // At least one actor-tagged action for each of the two actors.
    let leader_actions = script
        .actions
        .iter()
        .filter(|s| s.actor.as_deref() == Some("leader"))
        .count();
    let invitee_actions = script
        .actions
        .iter()
        .filter(|s| s.actor.as_deref() == Some("invitee"))
        .count();
    assert!(leader_actions >= 2, "leader should drive >= 2 actions, got {}", leader_actions);
    assert!(invitee_actions >= 2, "invitee should drive >= 2 actions, got {}", invitee_actions);
}

#[test]
fn legacy_yaml_resolves_to_default_actor() {
    let yaml = r#"
name: tiny
character: th_walker
actions:
  - type: wait
    ms: 50
  - type: ping
"#;
    let script = Script::from_yaml(yaml).expect("parse legacy yaml");
    assert!(!script.is_multi_actor());
    assert_eq!(script.actions.len(), 2);
    assert_eq!(script.resolve_actor(&script.actions[0]), DEFAULT_ACTOR_ID);
    assert_eq!(script.resolve_actor(&script.actions[1]), DEFAULT_ACTOR_ID);
}

#[test]
fn mixed_yaml_defaults_to_first_actor_when_tag_absent() {
    let yaml = r#"
name: mixed
actors:
  - id: a
    character: th_walker
  - id: b
    character: th_hunter
actions:
  - type: ping              # no actor, should default to "a"
  - actor: b
    type: ping
"#;
    let script = Script::from_yaml(yaml).expect("parse mixed yaml");
    assert_eq!(script.resolve_actor(&script.actions[0]), "a");
    assert_eq!(script.resolve_actor(&script.actions[1]), "b");
}
