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
}

impl AgentUsage {
    pub fn valid(&self) -> bool {
        self.profiles.len() <= 128
            && self.profiles.iter().all(|profile| {
                profile.name.len() <= 256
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
