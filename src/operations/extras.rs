use super::*;

#[derive(Default, Debug)]
pub struct Batch {
    pub links: Vec<String>,
    pub duplicates: Vec<usize>,
    pub invalid: Vec<usize>,
}

impl Batch {
    pub fn parse(text: &str) -> Self {
        let mut seen = HashSet::new();
        let mut batch = Self::default();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if line.len() > 32 * 1024 || task_url(line).is_err() {
                batch.invalid.push(i + 1);
                continue;
            }
            let parsed = Url::parse(line).unwrap();
            let mut keys: Vec<String> = Vec::new();
            if parsed.scheme() == "magnet" {
                keys.extend(
                    parsed
                        .query_pairs()
                        .filter(|(key, _)| key == "xt")
                        .map(|(_, value)| value.to_ascii_lowercase()),
                );
            } else {
                keys.push(parsed.to_string());
            }
            if keys.iter().any(|k| seen.contains(k)) {
                batch.duplicates.push(i + 1);
            } else {
                batch.links.push(line.to_owned());
            }
            seen.extend(keys);
        }
        batch
    }

    pub fn can_submit(&self) -> bool {
        self.invalid.is_empty() && !self.links.is_empty()
    }

    pub fn summary(&self) -> String {
        let mut s = tr!("{} unique", self.links.len());
        for (list, label) in [
            (&self.invalid, tr!("Invalid")),
            (&self.duplicates, tr!("Duplicates skipped")),
        ] {
            if !list.is_empty() {
                let lines = list
                    .iter()
                    .take(5)
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                s += &tr!(
                    "  ·  {} (line {}{})",
                    label,
                    lines,
                    if list.len() > 5 { "…" } else { "" }
                );
            }
        }
        s
    }
}

#[derive(Clone, Debug, Default)]
pub struct Task {
    pub id: String,
    pub file_id: String,
    pub name: String,
    pub status: String,
    pub message: String,
    pub progress: f32,
    pub subtasks: Vec<(String, String, f32)>,
}

impl Task {
    pub fn success(&self) -> bool {
        matches!(
            self.status.to_ascii_lowercase().as_str(),
            "complete" | "completed" | "success" | "done" | "phase_type_complete"
        )
    }

    pub fn failed(&self) -> bool {
        matches!(
            self.status.to_ascii_lowercase().as_str(),
            "error" | "failed" | "failure" | "cancelled" | "canceled" | "phase_type_error"
        )
    }

    fn from_json(id: &str, v: &Value) -> Self {
        let progress = |v: &Value| {
            number(&v["progress"])
                .map(|x| (x / 100.).clamp(0., 1.) as f32)
                .unwrap_or(-1.)
        };
        let subtasks = v["subtasks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| (text(&s["file_name"]), text(&s["status"]), progress(s)))
            .collect();
        let name = text(&v["file_name"]);
        Self {
            id: id.into(),
            file_id: text(&v["file_id"]),
            name: if name.is_empty() {
                text(&v["name"])
            } else {
                name
            },
            status: text(&v["status"]),
            message: text(&v["message"]),
            progress: progress(v),
            subtasks,
        }
    }
}

#[derive(Default)]
pub struct Added {
    pub ids: Vec<String>,
    pub accepted: usize,
    pub failed: Vec<String>,
    pub error: Option<anyhow::Error>,
}

impl Cloud {
    pub fn add_batch(&self, links: Vec<String>, parent: &str) -> Added {
        let mut result = Added::default();
        let mut iter = links.into_iter();
        while let Some(link) = iter.next() {
            let add = || -> Result<Value> {
                task_url(&link)?;
                self.json(vec![
                    "task".into(),
                    "add".into(),
                    format!("--parent={parent}"),
                    "--".into(),
                    link.clone(),
                ])
            };
            match add() {
                Ok(v) => {
                    result.accepted += 1;
                    if let Some(id) = v["task_id"].as_str().filter(|s| !s.is_empty()) {
                        result.ids.push(id.to_owned());
                    }
                }
                Err(e) => {
                    result.failed.push(link);
                    let access = e.is::<PermissionRequired>();
                    result.error = Some(e);
                    if access {
                        result.failed.extend(iter);
                        break;
                    }
                }
            }
        }
        result
    }

    pub fn task(&self, id: &str) -> Result<Task> {
        identifier(id)?;
        let v: Value = self.json(vec!["task".into(), "get".into(), "--".into(), id.into()])?;
        let result = Task::from_json(id, &v);
        ensure!(!result.status.is_empty(), tr!("Task status unavailable."));
        Ok(result)
    }

    pub fn share_entries(
        &self,
        link: &str,
        password: &str,
        parent: &str,
        cursor: &str,
    ) -> Result<Records> {
        let id = share_id(link)?;
        ensure!(
            !password.chars().any(char::is_control),
            tr!("Check the share passcode.")
        );
        let mut args = vec![
            "share".into(),
            "get".into(),
            format!("--password={password}"),
            "--limit=100".into(),
        ];
        if !parent.is_empty() {
            args.push(format!("--parent={parent}"));
        }
        if !cursor.is_empty() {
            args.push(format!("--token={cursor}"));
        }
        args.extend(["--".into(), id]);
        let data: Value = self.json(args)?;
        let mut rows = Vec::new();
        for file in data["file_list"]
            .as_array()
            .context(tr!("PikPak did not return a shared file list."))?
        {
            let id = text(&file["id"]);
            if id.is_empty() || id.contains(',') {
                continue;
            }
            let folder = text(&file["kind"]).to_ascii_lowercase().contains("folder");
            let size = number(&file["size"])
                .map(|bytes| crate::cloud::format_size(bytes as u64))
                .unwrap_or_else(|| text(&file["size"]));
            rows.push(Record {
                id,
                title: text(&file["name"]),
                detail: if folder { "Folder".into() } else { size },
                progress: None,
                running: false,
            });
        }
        Ok(Records {
            rows,
            next: next_token(&data, cursor),
        })
    }

    pub fn restore_selected(
        &self,
        link: &str,
        password: &str,
        parent: &str,
        ids: &[String],
    ) -> Result<String> {
        let id = share_id(link)?;
        ensure!(
            !ids.is_empty()
                && ids
                    .iter()
                    .all(|x| identifier(x).is_ok() && !x.contains(',')),
            tr!("Select shared items first.")
        );
        ensure!(
            !password.chars().any(char::is_control),
            tr!("Check the share passcode.")
        );
        let args = vec![
            "share".into(),
            "restore".into(),
            format!("--password={password}"),
            format!("--parent={parent}"),
            format!("--file-ids={}", ids.join(",")),
            "--".into(),
            id,
        ];
        self.execute(&args, Duration::from_secs(120), true)?;
        Ok(tr!("Requested saving {} selected items.", ids.len()))
    }

    pub fn restore_history(&self, cursor: &str) -> Result<Records> {
        let mut args = vec!["share".into(), "history".into(), "--limit=100".into()];
        if !cursor.is_empty() {
            args.push(format!("--token={cursor}"));
        }
        let data: Value = self.json(args)?;
        let rows = data["records"]
            .as_array()
            .context(tr!("Restore history unavailable."))?
            .iter()
            .map(|r| Record {
                id: text(&r["id"]),
                title: text(&r["title"]),
                detail: text(&r["created"]),
                progress: None,
                running: false,
            })
            .collect();
        Ok(Records {
            rows,
            next: next_token(&data, cursor),
        })
    }
}

fn next_token(v: &Value, current: &str) -> String {
    v["next_page_token"]
        .as_str()
        .filter(|s| *s != current)
        .unwrap_or_default()
        .into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_skips_different_labels_for_one_topic() {
        let batch = Batch::parse(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=one\nmagnet:?dn=other&xt=urn%3Abtih%3A0123456789ABCDEF0123456789ABCDEF01234567\ninvalid\nhttps://example.org/\nhttps://example.org",
        );
        assert_eq!(batch.links.len(), 2);
        assert_eq!(batch.duplicates, [2, 5]);
        assert_eq!(batch.invalid, [3]);
    }
    #[test]
    fn batch_rejects_short_topics_without_poisoning_duplicate_detection() {
        let v1 = "urn:btih:0123456789abcdef0123456789abcdef01234567";
        let v2 = format!("urn:btmh:1220{}", "ab".repeat(32));
        let hybrid = format!("magnet:?xt={v1}&xt={v2}&dn=Demo%20clip");
        let batch = Batch::parse(&format!(
            "magnet:?xt=urn:btih:x\nmagnet:?xt=urn:btmh:x\n{hybrid}\nmagnet:?xt={}\nmagnet:?xt={}\n",
            v1.to_ascii_uppercase(),
            v2.to_ascii_uppercase()
        ));
        assert_eq!(batch.links, [hybrid]);
        assert!(!batch.can_submit());
        assert_eq!(batch.invalid, [1, 2]);
        assert_eq!(batch.duplicates, [4, 5]);
        assert!(!Batch::parse("   ").can_submit());
        assert!(Batch::parse(&format!("magnet:?xt={v1}\nmagnet:?xt={v1}")).can_submit());
    }

    #[test]
    fn task_details_keep_file_and_subtask_progress() {
        let t = Task::from_json(
            "a",
            &serde_json::json!({"status":"Complete","file_id":"vid","subtasks":[{"file_name":"one","progress":"62%"}]}),
        );
        assert!(t.success());
        assert_eq!(t.file_id, "vid");
        assert_eq!(t.subtasks[0].2, 0.62);
    }
}
