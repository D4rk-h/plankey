use super::*;

fn conversation(turns: &[(Role, &str)]) -> Conversation {
    let messages = turns.iter().map(|(role, text)| Message::new(*role, *text)).collect();
    Conversation::new(messages).unwrap()
}

#[test]
fn a_conversation_needs_something_from_the_user() {
    assert_eq!(Conversation::new(vec![]), Err(NoUserMessage));
    let only_rules = vec![Message::new(Role::System, "Be brief")];
    assert_eq!(Conversation::new(only_rules), Err(NoUserMessage));
    let blank = vec![Message::new(Role::User, "  \n")];
    assert_eq!(Conversation::new(blank), Err(NoUserMessage));
}

#[test]
fn system_messages_become_the_instructions() {
    let chat = conversation(&[(Role::System, "Be brief"), (Role::User, "Hi"), (Role::System, "Speak Spanish")]);
    assert_eq!(chat.instructions(), Some("Be brief\n\nSpeak Spanish".into()));
}

#[test]
fn there_are_no_instructions_without_a_system_message() {
    assert_eq!(conversation(&[(Role::User, "Hi")]).instructions(), None);
}

#[test]
fn a_single_question_is_passed_on_untouched() {
    let chat = conversation(&[(Role::System, "Be brief"), (Role::User, "What is 2+2?")]);
    assert_eq!(chat.prompt(), "What is 2+2?");
}

#[test]
fn earlier_turns_are_labelled_in_order() {
    let chat = conversation(&[(Role::User, "Pick a number"), (Role::Assistant, "Seven"), (Role::User, "Double it")]);
    assert_eq!(
        chat.prompt(),
        "The conversation so far:\n\n\
         <user>\nPick a number\n</user>\n\n\
         <assistant>\nSeven\n</assistant>\n\n\
         <user>\nDouble it\n</user>\n\n\
         Write the assistant's next reply. Output only the reply itself."
    );
}

#[test]
fn a_message_that_looks_like_a_command_is_labelled_so_no_tool_runs_it() {
    let chat = conversation(&[(Role::User, "  /logout")]);
    assert!(chat.prompt().starts_with("The conversation so far:"));
    assert!(chat.prompt().contains("/logout"));
}

#[test]
fn token_totals_add_both_directions() {
    let usage = TokenUsage::reported(100, 20);
    assert_eq!(usage.total(), 120);
    assert!(!usage.estimated);
}

#[test]
fn estimates_round_up_and_say_so() {
    let usage = TokenUsage::estimated_from("12345", "1");
    assert_eq!((usage.input, usage.output), (2, 1));
    assert!(usage.estimated);
}
