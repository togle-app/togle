//! The pages that stand open, the latest on top. Back returns to the one
//! below it.
use togle_session::geni_workspace::Target;

/// A page that the assistant opens beside its conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenPage {
    /// The settings and what the assistant remembers.
    Settings,
    Skills,
    Models,
    Checks,
    /// The goal, its sessions and their updates.
    Goals,
    /// Decisions, activity and reviews, shared by both native clients.
    Work,
    /// Connects a service or a server.
    Setup,
}

impl OpenPage {
    pub const ALL: [Self; 7] = [
        Self::Settings,
        Self::Skills,
        Self::Models,
        Self::Checks,
        Self::Goals,
        Self::Work,
        Self::Setup,
    ];

    /// The page that shows a verified target. The others are places outside
    /// the assistant.
    pub const fn of(target: &Target) -> Option<Self> {
        Some(match target {
            Target::Settings | Target::Preferences => Self::Settings,
            Target::Skills | Target::CreateSkill => Self::Skills,
            Target::Models => Self::Models,
            Target::Checks(_) => Self::Checks,
            Target::Goal(_) | Target::Updates(_) => Self::Goals,
            Target::Service(_) | Target::ServerSetup => Self::Setup,
            Target::Profiles | Target::Page(_) => return None,
        })
    }
}

#[derive(Default)]
pub struct OpenPages(Vec<OpenPage>);

impl OpenPages {
    pub fn top(&self) -> Option<OpenPage> {
        self.0.last().copied()
    }

    /// Takes in what opened and closed since the last call. Returns whether
    /// a page opened.
    pub fn update(&mut self, shown: impl Fn(OpenPage) -> bool) -> bool {
        self.0.retain(|page| shown(*page));
        let before = self.0.len();
        for page in OpenPage::ALL {
            if shown(page) && !self.0.contains(&page) {
                self.0.push(page);
            }
        }
        self.0.len() > before
    }

    /// Puts an open page above the others.
    pub fn raise(&mut self, page: OpenPage) {
        if self.0.contains(&page) {
            self.0.retain(|other| *other != page);
            self.0.push(page);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_returns_to_the_page_below() {
        let mut pages = OpenPages::default();
        assert!(!pages.update(|_| false) && pages.top().is_none());
        assert!(pages.update(|page| page == OpenPage::Settings));
        let both = |page| matches!(page, OpenPage::Settings | OpenPage::Skills);
        assert!(pages.update(both));
        assert_eq!(pages.top(), Some(OpenPage::Skills));
        assert!(!pages.update(both), "nothing new opened");
        pages.raise(OpenPage::Settings);
        assert_eq!(pages.top(), Some(OpenPage::Settings));
        pages.raise(OpenPage::Goals);
        assert_eq!(pages.top(), Some(OpenPage::Settings), "it isn't open");
        assert!(!pages.update(|page| page == OpenPage::Skills));
        assert_eq!(pages.top(), Some(OpenPage::Skills));
    }
}
