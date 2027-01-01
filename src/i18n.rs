use std::sync::atomic::{AtomicU8, Ordering};

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub(crate) enum Language {
    #[serde(rename = "zh-Hant")]
    Traditional = 1,
    #[serde(rename = "zh-Hans")]
    Simplified = 2,
    #[default]
    #[serde(rename = "en", other)]
    English = 0,
}

// Only the UI thread changes the language. Workers read one index for each message.
static CURRENT: AtomicU8 = AtomicU8::new(Language::English as u8);

impl Language {
    pub(crate) fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Traditional,
            2 => Self::Simplified,
            _ => Self::English,
        }
    }

    pub(crate) fn current() -> Self {
        Self::from_index(CURRENT.load(Ordering::Relaxed).into())
    }

    pub(crate) fn select(self) -> anyhow::Result<()> {
        slint::select_bundled_translation(match self {
            Self::English => "en",
            Self::Traditional => "zh-Hant",
            Self::Simplified => "zh-Hans",
        })?;
        CURRENT.store(self as u8, Ordering::Relaxed);
        Ok(())
    }

    // Only for already visible, application-owned status labels. Never translate
    // filenames, user input or identifiers received from the CLI.
    pub(crate) fn refresh_status(self, label: &slint::SharedString) -> slint::SharedString {
        MESSAGES
            .iter()
            .find(|row| row[self as usize] == label.as_str())
            .map_or_else(|| label.clone(), |row| row[Self::current() as usize].into())
    }
}

pub(crate) fn message(index: usize) -> &'static str {
    MESSAGES[index][Language::current() as usize]
}

/// Translate known service values only for display. Callers keep the original
/// status for filtering, authorization and polling.
pub(crate) fn service_label(value: &str) -> &str {
    if Language::current() == Language::English {
        return value;
    }
    let key = value.to_ascii_lowercase();
    match key.strip_prefix("phase_type_").unwrap_or(&key) {
        "pending" => tr!("Pending"),
        "waiting" => tr!("Waiting"),
        "running" => tr!("Running"),
        "processing" => tr!("Processing"),
        "paused" => tr!("Paused"),
        "stopped" => tr!("Stopped"),
        "complete" | "completed" | "done" | "success" => tr!("Complete"),
        "failed" | "failure" => tr!("Failed"),
        "error" => tr!("Error"),
        "cancelled" | "canceled" => tr!("Cancelled"),
        "active" => tr!("Active"),
        "expired" => tr!("Expired"),
        "folder" | "drive#folder" => tr!("Folder"),
        "file" | "drive#file" => tr!("File"),
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_messages_revert_to_english_and_unknown_text_stays_intact() {
        assert_eq!(
            Language::Traditional.refresh_status(&"檢查更新".into()),
            "Check for updates"
        );
        assert_eq!(
            Language::Simplified.refresh_status(&"更新并重启".into()),
            "Update & restart"
        );
        let unknown = slint::SharedString::from("A / {name} · 測試");
        assert_eq!(Language::Traditional.refresh_status(&unknown), unknown);
        assert_eq!(
            tr!("Results for “{}”", unknown),
            "Results for “A / {name} · 測試”"
        );
    }
}
