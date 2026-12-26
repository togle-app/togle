//! Data for Agents usage panels. Never includes prompts, file paths,
//! transcript identifiers or authentication details.
use super::{LimitWindow, Provider, SessionCost};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AgentUsage {
    pub pending: bool,
    pub unavailable: bool,
    pub partial: bool,
    pub checked_at: i64,
    pub profiles: Vec<ProfileUsage>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileUsage {
    pub provider: Provider,
    pub name: String,
    pub weekly_tokens: Option<u64>,
    pub partial: bool,
    pub limits: Vec<LimitWindow>,
    /// Session costs are not an account total and are never added to token readings.
    pub session_costs: Vec<SessionCost>,
    /// The same mark on every computer that is signed in with this account.
    /// It says nothing else about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

impl AgentUsage {
    pub fn valid(&self) -> bool {
        self.profiles.len() <= 128
            && self.profiles.iter().all(|profile| {
                let mark = |mark: &String| {
                    mark.len() <= 64 && mark.bytes().all(|byte| byte.is_ascii_alphanumeric())
                };
                profile.name.len() <= 256
                    && profile.account.as_ref().is_none_or(mark)
                    && !profile.name.chars().any(char::is_control)
                    && profile.limits.len() <= 2
                    && profile
                        .limits
                        .iter()
                        .all(|window| window.used_percent <= 1000)
                    && profile.session_costs.len() <= 16
                    && profile.session_costs.iter().all(|cost| {
                        cost.amount.is_finite()
                            && cost.amount >= 0.
                            && (1..=16).contains(&cost.currency.len())
                            && cost
                                .currency
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric())
                    })
            })
    }
}
