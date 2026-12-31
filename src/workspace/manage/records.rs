use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TaskPhase {
    #[default]
    All,
    Pending,
    Running,
    Error,
    Complete,
}

impl TaskPhase {
    pub fn from_index(index: i32) -> Option<Self> {
        Some(match index {
            0 => Self::All,
            1 => Self::Pending,
            2 => Self::Running,
            3 => Self::Error,
            4 => Self::Complete,
            _ => return None,
        })
    }

    pub fn argument(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Pending => Some("pending"),
            Self::Running => Some("running"),
            Self::Error => Some("error"),
            Self::Complete => Some("complete"),
        }
    }
}

#[derive(Default)]
pub(super) struct Selection {
    pub phase: TaskPhase,
    pub picked: BTreeMap<String, String>,
    pub pending: Vec<String>,
}

impl Selection {
    pub fn filter(&mut self, phase: TaskPhase) {
        self.phase = phase;
        self.clear();
    }

    pub fn clear(&mut self) {
        self.picked.clear();
        self.pending.clear();
    }

    pub fn toggle(&mut self, id: &str, title: &str) {
        if self.picked.remove(id).is_none() {
            self.picked.insert(id.into(), title.into());
        }
    }

    pub fn confirm(&mut self) -> String {
        self.pending = self.picked.keys().cloned().collect();
        self.picked.values().cloned().collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_survives_pages_and_confirmation_is_a_snapshot() {
        let mut state = Selection::default();
        state.toggle("page-one", "First");
        state.toggle("page-two", "Second");
        assert_eq!(state.confirm(), "First\nSecond");
        state.toggle("page-one", "First");
        assert_eq!(state.pending, ["page-one", "page-two"]);
        assert_eq!(state.picked.len(), 1);
    }

    #[test]
    fn every_filter_clears_selection_and_confirmation() {
        for index in 0..=4 {
            let mut state = Selection::default();
            state.toggle("old", "Old filter");
            state.confirm();
            state.filter(TaskPhase::from_index(index).unwrap());
            assert!(state.picked.is_empty());
            assert!(state.pending.is_empty());
        }
        assert!(TaskPhase::from_index(5).is_none());
        assert_eq!(TaskPhase::Running.argument(), Some("running"));
        assert_eq!(TaskPhase::All.argument(), None);
    }
}
