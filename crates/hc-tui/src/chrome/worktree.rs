// Derived from herdr src/client/shell/state.rs (Apache-2.0).
//! Worktree overlay state (issue #129): the reference's create/open
//! overlays. hc-tui carries the machine and repo root the reference's
//! server owns, because its git runs through `machine.exec`.

use super::text_editor::TextEditor;

pub(crate) enum WorktreeOverlay {
    Create(WorktreeCreate),
    Open(WorktreeOpen),
    Remove(WorktreeRemove),
}

impl WorktreeOverlay {
    /// A step in flight swallows Esc and the cancel button, like the
    /// reference's `creating`/`opening`/`removing` guards.
    pub(crate) fn busy(&self) -> bool {
        match self {
            Self::Create(create) => create.creating,
            Self::Open(open) => open.opening,
            Self::Remove(remove) => remove.removing,
        }
    }
}

pub(crate) struct WorktreeCreate {
    pub machine: Option<String>,
    pub repo_name: String,
    /// The main checkout the add command runs against.
    pub repo_root: String,
    /// The expanded worktrees root, for the path preview on every edit.
    pub directory: String,
    pub branch: TextEditor,
    pub checkout_path: String,
    pub error: Option<String>,
    pub creating: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct WorktreeOpenEntry {
    pub path: String,
    pub branch: Option<String>,
    pub is_linked_worktree: bool,
    pub is_detached: bool,
    pub open_workspace_id: Option<String>,
    pub label: String,
}

impl WorktreeOpenEntry {
    pub(crate) fn status_label(&self) -> &'static str {
        if self.open_workspace_id.is_some() {
            "open"
        } else if self.branch.is_some() {
            ""
        } else if self.is_detached && self.is_linked_worktree {
            "detached"
        } else {
            "root"
        }
    }

    pub(crate) fn matches_query(&self, query: &TextEditor) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || format!(
                "{} {} {} {}",
                self.label,
                self.branch.as_deref().unwrap_or_default(),
                self.path,
                self.status_label()
            )
            .to_lowercase()
            .contains(&query)
    }
}

pub(crate) struct WorktreeOpen {
    pub machine: Option<String>,
    pub entries: Vec<WorktreeOpenEntry>,
    pub selected: usize,
    pub query: TextEditor,
    pub search_focused: bool,
    pub error: Option<String>,
    pub opening: bool,
}

impl WorktreeOpen {
    pub(crate) fn filtered_indices(&self) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| entry.matches_query(&self.query).then_some(index))
            .collect()
    }

    pub(crate) fn selected_entry_index(&self) -> Option<usize> {
        let filtered = self.filtered_indices();
        filtered
            .contains(&self.selected)
            .then_some(self.selected)
            .or_else(|| filtered.first().copied())
    }

    /// Up/Down clamp at the ends (the reference's
    /// `move_worktree_open_selection`).
    pub(crate) fn move_selection(&mut self, delta: isize) {
        let filtered = self.filtered_indices();
        if filtered.is_empty() {
            self.selected = 0;
            return;
        }
        let current = filtered
            .iter()
            .position(|index| *index == self.selected)
            .unwrap_or(0);
        let next = (current as isize + delta).clamp(0, filtered.len() as isize - 1) as usize;
        self.selected = filtered[next];
    }
}

/// The remove confirmation (issue #129): the reference's overlay plus
/// herdr-app's upfront dirty/unpushed-submodule warnings. `locked`
/// blocks the removal entirely; `force_confirmation` is the consent
/// for `--force`.
pub(crate) struct WorktreeRemove {
    pub workspace_id: String,
    pub machine: Option<String>,
    /// The main checkout the remove command runs against.
    pub repo_root: String,
    /// The linked checkout being removed.
    pub path: String,
    pub dirty: bool,
    pub unpushed: Vec<String>,
    /// Initialized submodules: git forces their removal, so the overlay
    /// names it even when nothing else is at risk.
    pub submodules: usize,
    pub locked: Option<String>,
    pub force_confirmation: bool,
    pub error: Option<String>,
    pub removing: bool,
}

impl WorktreeRemove {
    /// The warning lines shown above the status row (herdr-app `render`).
    pub(crate) fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.dirty {
            out.push("It has uncommitted changes: they will be lost.".into());
        }
        if !self.unpushed.is_empty() {
            out.push(format!(
                "Submodule {} has commits that aren't pushed anywhere: they will be lost.",
                self.unpushed.join(", ")
            ));
        }
        if self.submodules > 0 {
            out.push(format!(
                "It has {} submodule{}: they are removed with the checkout, forced.",
                self.submodules,
                if self.submodules == 1 { "" } else { "s" }
            ));
        }
        out
    }

    /// What this confirmation showed, for the re-checks to compare.
    pub(crate) fn consent(&self) -> crate::operations::RemoveConsent {
        crate::operations::RemoveConsent {
            dirty: self.dirty,
            unpushed: self.unpushed.clone(),
            submodules: self.submodules,
        }
    }

    pub(crate) fn locked_message(&self) -> Option<String> {
        self.locked.as_deref().map(crate::worktree::locked_message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(branch: Option<&str>, open: bool) -> WorktreeOpenEntry {
        WorktreeOpenEntry {
            path: "/w/repo/feat".into(),
            branch: branch.map(str::to_owned),
            is_linked_worktree: true,
            is_detached: branch.is_none(),
            open_workspace_id: open.then(|| "space:1:a".to_owned()),
            label: "repo".into(),
        }
    }

    #[test]
    fn status_labels_follow_the_reference() {
        assert_eq!(entry(Some("feat"), true).status_label(), "open");
        assert_eq!(entry(Some("feat"), false).status_label(), "");
        assert_eq!(entry(None, false).status_label(), "detached");
        let mut root = entry(None, false);
        root.is_linked_worktree = false;
        assert_eq!(root.status_label(), "root");
    }

    #[test]
    fn selection_clamps_and_filter_falls_back_to_the_first_match() {
        let mut open = WorktreeOpen {
            machine: None,
            entries: vec![entry(Some("a"), false), entry(Some("b"), false)],
            selected: 0,
            query: TextEditor::default(),
            search_focused: false,
            error: None,
            opening: false,
        };
        open.move_selection(-1);
        assert_eq!(open.selected, 0);
        open.move_selection(1);
        assert_eq!(open.selected, 1);
        open.move_selection(1);
        assert_eq!(open.selected, 1);
        open.query.insert("b");
        assert_eq!(open.selected_entry_index(), Some(1));
        open.selected = 0;
        assert_eq!(open.selected_entry_index(), Some(1));
        open.query.clear();
        open.query.insert("zzz");
        assert_eq!(open.selected_entry_index(), None);
    }
}
