//! What a list of sessions shows, and which devices are closed meanwhile.
use std::collections::BTreeSet;
use togle_native_terminal::ui::SessionFilter;

/// Devices closed while a search or filter is on. The next search opens them
/// again, and the full list keeps its own arrangement.
#[derive(Default)]
pub struct FilteredFolds {
    search: String,
    filter: SessionFilter,
    pub local: bool,
    paired: BTreeSet<String>,
}

pub struct Scope<'a> {
    pub search: &'a str,
    pub filter: SessionFilter,
    pub folds: &'a mut FilteredFolds,
}

impl FilteredFolds {
    pub fn follow(&mut self, search: &str, filter: SessionFilter) {
        if self.search != search || self.filter != filter {
            *self = Self {
                search: search.to_owned(),
                filter,
                ..Self::default()
            };
        }
    }
}

impl Scope<'_> {
    pub fn filtering(&self) -> bool {
        self.filter != SessionFilter::All || !self.search.trim().is_empty()
    }

    /// Whether a device is closed. `folded` is its state in the full list.
    pub fn closed(&self, device: &str, folded: bool) -> bool {
        if self.filtering() {
            self.folds.paired.contains(device)
        } else {
            folded
        }
    }

    pub fn toggle(&mut self, device: &str, folded: &mut bool) {
        if !self.filtering() {
            *folded = !*folded;
        } else if !self.folds.paired.remove(device) {
            self.folds.paired.insert(device.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_search_opens_devices_and_the_full_list_keeps_its_folds() {
        let mut folds = FilteredFolds::default();
        let mut laptop = true;
        folds.follow("release", SessionFilter::All);
        let mut scope = Scope {
            search: "release",
            filter: SessionFilter::All,
            folds: &mut folds,
        };
        assert!(!scope.closed("laptop", laptop));
        scope.toggle("laptop", &mut laptop);
        assert!(laptop && scope.closed("laptop", laptop));
        assert!(!scope.closed("server", false));

        folds.local = true;
        folds.follow("release", SessionFilter::All);
        assert!(folds.local);
        folds.follow("release", SessionFilter::Working);
        assert!(!folds.local);
        let mut scope = Scope {
            search: "release",
            filter: SessionFilter::Working,
            folds: &mut folds,
        };
        assert!(!scope.closed("laptop", laptop));

        scope.search = " ";
        scope.filter = SessionFilter::All;
        assert!(scope.closed("laptop", laptop));
        scope.toggle("laptop", &mut laptop);
        assert!(!laptop);
    }
}
