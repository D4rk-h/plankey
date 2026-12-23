use super::*;

fn choice(text: &str) -> Result<ModelChoice, ModelError> {
    text.parse()
}

#[test]
fn a_model_is_a_tool_and_a_name() {
    let choice = choice("claude/sonnet").unwrap();
    assert_eq!(choice.model.provider(), ProviderId::Claude);
    assert_eq!(choice.model.name(), "sonnet");
    assert_eq!(choice.effort, None);
}

#[test]
fn an_effort_can_follow_the_model() {
    let choice = choice("codex/gpt-6.2-sol@xhigh").unwrap();
    assert_eq!(choice.model.name(), "gpt-6.2-sol");
    assert_eq!(choice.effort, Some(Effort::XHigh));
}

#[test]
fn opencode_names_keep_their_own_slash() {
    let choice = choice("opencode/opencode-go/kimi-k3").unwrap();
    assert_eq!(choice.model.provider(), ProviderId::OpenCode);
    assert_eq!(choice.model.name(), "opencode-go/kimi-k3");
}

#[test]
fn a_choice_prints_the_way_it_is_written() {
    for text in ["claude/sonnet", "kimi/k3@low", "opencode/opencode-go/kimi-k3"] {
        assert_eq!(choice(text).unwrap().to_string(), text);
    }
}

#[test]
fn an_unknown_tool_is_named_in_the_error() {
    assert_eq!(choice("gemini/pro"), Err(ModelError::UnknownTool("gemini".into())));
}

#[test]
fn a_model_without_a_tool_is_rejected() {
    assert_eq!(choice("gpt-4o"), Err(ModelError::MissingTool("gpt-4o".into())));
}

#[test]
fn an_unknown_effort_is_rejected() {
    assert_eq!(choice("claude/opus@ultra"), Err(ModelError::UnknownEffort("ultra".into())));
}

#[test]
fn names_that_could_be_read_as_options_or_commands_are_rejected() {
    let hostile = [
        "claude/--dangerously-skip-permissions",
        "claude/",
        "claude/sonnet --tools Bash",
        "claude/sonnet&calc",
        "claude/sonnet\"",
        "claude/sonnet%PATH%",
        "claude/sonnet[1m]",
        "claude/../x",
        "opencode/opencode-go//x",
        "opencode/opencode-go/",
    ];
    for text in hostile {
        assert!(matches!(choice(text), Err(ModelError::InvalidName(_))), "{text} was accepted");
    }
}

#[test]
fn a_very_long_name_is_rejected() {
    let text = format!("claude/{}", "a".repeat(101));
    assert!(matches!(choice(&text), Err(ModelError::InvalidName(_))));
}

#[test]
fn every_effort_survives_a_round_trip() {
    for effort in Effort::ALL {
        assert_eq!(effort.as_str().parse::<Effort>(), Ok(effort));
    }
}
