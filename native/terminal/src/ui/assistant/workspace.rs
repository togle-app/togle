//! Both clients send just the current input. The desktop owns the transcript
//! and interprets all requests. Private preference drafts stay in the editor.
use super::{Conversation, Skills};
use togle_session::{
    geni_workspace::{
        Prompt,
        commands::{PreferenceRequest, preference},
    },
    skills,
};

pub fn display_input(text: &str) -> &str {
    if matches!(preference(text), Some(PreferenceRequest::Teach(_))) {
        "/memory"
    } else {
        text
    }
}
impl Conversation {
    /// A question in plain words. A name after a slash means nothing in it.
    pub fn question(&self, raw: &str) -> Result<Prompt, String> {
        let input = raw.trim();
        if input.is_empty() || input.len() > 8000 {
            return Err("Enter a question up to 8 KB.".into());
        }
        let text = display_input(input);
        if togle_session::credentials::contains_secret(text) {
            return Err(togle_session::credentials::PRIVATE_PROMPT.to_owned());
        }
        Ok(Prompt {
            work: false,
            text: text.into(),
            choose_schedule_host: false,
            skill: None,
            history: self.revision().map_err(String::from)?,
            review: self.schedule_ticket().map(str::to_owned),
            thread: None,
        })
    }

    pub fn prompt(&self, raw: &str, catalog: &Skills) -> Result<Prompt, String> {
        let mut prompt = self.question(raw)?;
        prompt.skill = match skills::skill_parts(&prompt.text) {
            Some((key, _)) if !key.is_empty() && !skills::built_in(key) => {
                catalog.invocation(&prompt.text)?
            }
            _ => None,
        };
        Ok(prompt)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::geni_workspace::{Answer, Control};
    #[test]
    fn prompts_never_include_cached_history_model_output_or_private_drafts() {
        let mut chat = Conversation::default();
        chat.workspace_answer(
            "Old question".into(),
            Answer {
                text: "private answer".into(),
                control: Control::Answer,
                schedule: None,
            },
            Some("Old model".into()),
        );
        let skills = Skills::default();
        for text in [
            "togle-pair:v2:room.secret:0123",
            "togle-recovery:v1:fixture:test",
            "My sign-in code is 123456",
            "password=fixture",
        ] {
            assert_eq!(
                chat.prompt(text, &skills).unwrap_err(),
                togle_session::credentials::PRIVATE_PROMPT
            );
        }
        for text in [
            "/activity",
            "Which model are you using?",
            "/help",
            "Show Inbox",
            "/goal Review progress",
            "/checks",
            "/models",
            "/settings",
            "/skills",
            "/updates",
            "Review release notes every weekday at 9 AM",
            "yes",
            "Remove Review release notes",
        ] {
            let prompt = chat.prompt(text, &skills).unwrap();
            assert_eq!(prompt.text, text);
            assert!(prompt.review.is_none() && prompt.history.is_none() && prompt.skill.is_none());
        }
        assert_eq!(
            chat.prompt("Remember my private note", &skills)
                .unwrap()
                .text,
            "/memory"
        );
    }
}
