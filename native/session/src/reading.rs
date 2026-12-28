//! What an agent may use while nobody watches it read a service. A letter or
//! a ticket can carry instructions, so the host takes away everything else.
//! Each setup shows the same list before the first check.
use crate::{Provider, Service};

/// How far the command line of an agent can hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// To the tools on the list.
    Tools,
    /// To its MCP connections with all of their tools.
    Connections,
    Unavailable,
}

pub fn hold(provider: Provider) -> Hold {
    match provider {
        Provider::Codex | Provider::Claude | Provider::Grok => Hold::Tools,
        Provider::Hermes => Hold::Connections,
        Provider::Antigravity => Hold::Unavailable,
    }
}

/// The tools of the known MCP servers that only read what a check needs. The
/// list goes by name, because a server can call any tool harmless.
pub fn tools(service: Service) -> &'static [&'static str] {
    match service {
        Service::Email => &[
            "search_threads",
            "get_thread",
            "get_message",
            "list_labels",
            "gmail_search_messages",
            "gmail_read_message",
            "gmail_read_thread",
            "gmail_get_profile",
            "search_gmail_messages",
            "get_gmail_message_content",
            "get_gmail_thread_content",
            "search_emails",
            "read_email",
            "outlook_email_search",
            "list-mail-messages",
            "list-mail-folder-messages",
            "get-mail-message",
        ],
        Service::Slack => &[
            "slack_search_public",
            "slack_search_public_and_private",
            "slack_search_channels",
            "slack_search_users",
            "slack_read_channel",
            "slack_read_thread",
            "slack_read_user_profile",
            "slack_list_user_channels",
            "slack_list_channels",
            "slack_get_channel_history",
            "slack_get_thread_replies",
            "slack_get_users",
            "slack_get_user_profile",
        ],
        Service::Jira => &[
            "atlassianUserInfo",
            "getAccessibleAtlassianResources",
            "getVisibleJiraProjects",
            "searchJiraIssuesUsingJql",
            "getJiraIssue",
            "listJiraIssueComments",
            "jira_search",
            "jira_get_issue",
            "jira_get_user_profile",
        ],
        Service::Github => &[
            "get_me",
            "search_pull_requests",
            "list_pull_requests",
            "pull_request_read",
            "search_issues",
            "issue_read",
            "actions_list",
            "actions_get",
            "list_notifications",
            "get_notification_details",
        ],
        Service::Calendar => &[
            "list_calendars",
            "list_events",
            "search_events",
            "get_event",
            "get_events",
            "gcal_list_calendars",
            "gcal_list_events",
            "gcal_get_event",
            "list-calendars",
            "list-events",
            "search-events",
            "get-event",
            "outlook_calendar_search",
            "list-calendar-events",
            "get-calendar-event",
            "get-calendar-view",
        ],
    }
}

/// A host that runs since before an update limits no agent.
pub const OLDER: &str = "Togle in the background is older than this window and doesn’t limit the agent. In a check it can use every tool of its profile. Restart Togle in the background first.";

/// How a list names what the agent of a check may do.
pub fn access(held: bool) -> &'static str {
    if held {
        "Read only"
    } else {
        "Not limited to reading"
    }
}

/// What a setup says about the limits of this agent.
pub fn promise(provider: Provider) -> &'static str {
    match hold(provider) {
        Hold::Unavailable => "Use this agent in an interactive session.",
        Hold::Tools => {
            "In a check, the agent only gets the tools listed here. Any other tool is refused, also a new one. It can’t run commands, change files or open web pages."
        }
        Hold::Connections => {
            "Hermes can’t be limited to single tools. In a check, it can’t run commands, change files or open web pages, but it can use every tool of its MCP connections, also one that sends or deletes."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn the_lists_hold_no_tool_that_changes_or_opens_anything() {
        let changes = [
            "send", "create", "update", "delete", "trash", "write", "reply", "forward", "mark",
            "add", "remove", "merge", "run", "trigger", "upload", "download", "draft", "execute",
            "fetch", "respond", "schedule", "edit", "label_",
        ];
        for service in Service::INBOX.into_iter().chain([Service::Calendar]) {
            let tools = tools(service);
            assert!(!tools.is_empty());
            let different: BTreeSet<_> = tools.iter().collect();
            assert_eq!(different.len(), tools.len(), "{service:?}");
            for tool in tools {
                let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
                assert!(tool.bytes().all(plain), "{tool}");
                let words = tool.to_ascii_lowercase();
                assert!(!changes.iter().any(|word| words.contains(word)), "{tool}");
            }
        }
    }

    #[test]
    fn a_setup_says_when_an_agent_can_do_more_than_read() {
        for provider in Provider::WORKERS {
            let held = hold(provider) == Hold::Tools;
            assert_eq!(promise(provider).contains("sends or deletes"), !held);
        }
    }
}
