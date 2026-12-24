//! The remove worktree action (issue #129): the reference's confirmation
//! overlay with herdr-app's safety checks — linked checkouts only, dirty
//! and unpushed-submodule warnings, a locked worktree refuses, the
//! safety re-checks run before the space's terminals close and exit,
//! and `git worktree remove` keeps the branch.
//!
//! Derived from herdr src/client/shell/worktrees.rs (Apache-2.0) and
//! herdr-app defaults/mods/worktree/main.js (`remove`) (Apache-2.0).

use super::worktree::WorktreePending;
use super::*;
use crate::chrome::worktree::{WorktreeOverlay, WorktreeRemove};
use crate::operations::Action;
use std::time::{Duration, Instant};

/// How long the removal waits for the space's programs to stop writing
/// (herdr-app's 10 s deadline).
const REMOVE_WAIT: Duration = Duration::from_secs(10);

/// The close-and-wait state between the confirm and the git removal.
pub(super) struct RemoveWait {
    pub addresses: Vec<String>,
    /// Armed while the wait runs; `None` once it timed out, when only an
    /// explicit Enter retries (no armed wake, no automatic removal).
    pub deadline: Option<Instant>,
    /// The store request that closes the terminals: its error answers
    /// the wait.
    pub close_seq: u64,
    /// The close request succeeded. The git removal needs this as well
    /// as the terminals leaving the inventory: a failed `doc.set` can
    /// leave the layout pointing at a space whose programs still run.
    pub closed: bool,
}

impl App {
    /// Prepare facts landed: open the confirmation with the warnings the
    /// checks found. A locked worktree shows its reason and refuses.
    pub(super) fn open_remove_overlay(
        &mut self,
        workspace_id: &str,
        prep: &crate::operations::WorktreePrep,
    ) {
        let force_confirmation = prep.dirty || !prep.unpushed.is_empty();
        // The machine the action started on: a lookup now could miss a
        // workspace that vanished meanwhile and read as the local host.
        let machine = self
            .worktree_origin
            .as_ref()
            .and_then(|origin| origin.machine.clone());
        self.worktree = Some(WorktreeOverlay::Remove(WorktreeRemove {
            workspace_id: workspace_id.to_owned(),
            machine,
            repo_root: prep.facts.main.clone(),
            path: prep.facts.top.clone(),
            dirty: prep.dirty,
            unpushed: prep.unpushed.clone(),
            submodules: prep.submodules,
            locked: prep.locked.clone(),
            force_confirmation,
            error: None,
            removing: false,
        }));
    }

    /// Enter on the confirmation: re-check status, submodules and the
    /// lock first (herdr-app) — the space's terminals stay alive if
    /// anything changed or the checkout is locked. A retry while they
    /// still live re-arms the wait (herdr-app's "Press Enter to check
    /// again").
    pub(super) fn submit_worktree_remove(&mut self) {
        let retry = self.worktree_remove_wait.is_some();
        // Never confirm a deletion the last frame did not show in full.
        if !self.worktree_hits.confirm_visible {
            return;
        }
        let Some(WorktreeOverlay::Remove(remove)) = &mut self.worktree else {
            return;
        };
        if remove.removing || remove.locked.is_some() {
            return;
        }
        remove.error = None;
        if retry {
            if !self.worktree_wait_settled() {
                if let Some(wait) = &mut self.worktree_remove_wait {
                    wait.deadline = Some(Instant::now() + REMOVE_WAIT);
                }
                if let Some(WorktreeOverlay::Remove(remove)) = &mut self.worktree {
                    remove.removing = true;
                }
                return;
            }
            self.worktree_remove_wait = None;
            self.submit_worktree_remove_git();
            return;
        }
        remove.removing = true;
        let action = Action::WorktreeRecheck {
            machine: remove.machine.clone(),
            repo_root: remove.repo_root.clone(),
            path: remove.path.clone(),
            consent: remove.consent(),
        };
        self.submit_worktree_step(WorktreePending::Remove, action);
    }

    /// The re-checks passed: close the space's terminals and wait for
    /// them to exit before the git removal.
    pub(super) fn on_worktree_remove_checked(&mut self, core: &str) {
        if self.worktree_outcome_stale(core) {
            return;
        }
        let workspace_id = match &self.worktree {
            Some(WorktreeOverlay::Remove(remove)) if remove.removing => remove.workspace_id.clone(),
            _ => return,
        };
        // Only the endpoint the action started on: another endpoint may
        // carry a workspace with the same id.
        let ids: Vec<String> = self
            .origin_snapshot()
            .map(|s| &s.panes)
            .into_iter()
            .flatten()
            .filter(|p| p.workspace_id == workspace_id)
            .map(|p| p.pane_id.clone())
            .collect();
        if ids.is_empty() {
            self.submit_worktree_remove_git();
            return;
        }
        let Some(mut action) = self.close_action(&workspace_id, None, ids.clone()) else {
            self.submit_worktree_remove_git();
            return;
        };
        // The reference switches to the repo parent when the removed
        // workspace was active; prefer it for the fallback focus.
        if let Some(next) = self.parent_checkout_terminal(&workspace_id)
            && let Action::Close { next: fallback, .. } = &mut action
        {
            *fallback = Some(next);
        }
        if self.try_submit_action(action) {
            self.worktree_remove_wait = Some(RemoveWait {
                addresses: ids,
                deadline: Some(Instant::now() + REMOVE_WAIT),
                close_seq: self.actions_submitted,
                closed: false,
            });
        } else {
            self.release_worktree_busy();
        }
    }

    fn submit_worktree_remove_git(&mut self) {
        let Some(WorktreeOverlay::Remove(remove)) = &mut self.worktree else {
            return;
        };
        remove.removing = true;
        let action = Action::WorktreeRemove {
            machine: remove.machine.clone(),
            repo_root: remove.repo_root.clone(),
            path: remove.path.clone(),
            force: remove.force_confirmation,
            consent: remove.consent(),
        };
        self.submit_worktree_step(WorktreePending::Remove, action);
    }

    /// The repo parent workspace's terminal: same worktree group key,
    /// not a linked worktree, same machine, on the origin endpoint.
    fn parent_checkout_terminal(&self, workspace_id: &str) -> Option<String> {
        let origin = self.worktree_origin.as_ref()?;
        let snapshot = self.endpoint_snapshot(&origin.endpoint)?;
        let key = snapshot
            .workspaces
            .iter()
            .find(|w| w.workspace_id == workspace_id)?
            .worktree
            .as_ref()?
            .key
            .clone();
        let machine = self.workspace_machine_in(Some(&origin.endpoint), workspace_id);
        for parent in &snapshot.workspaces {
            if parent
                .worktree
                .as_ref()
                .is_some_and(|w| w.key == key && !w.is_linked_worktree)
                && self.workspace_machine_in(Some(&origin.endpoint), &parent.workspace_id)
                    == machine
            {
                let target = crate::chrome::navigate::WorkspaceNavigationTarget {
                    endpoint_id: origin.endpoint.clone(),
                    workspace_id: parent.workspace_id.clone(),
                    boot_id: String::new(),
                    generation: None,
                };
                if let Some(terminal) = self.workspace_terminal(&target) {
                    return Some(terminal);
                }
            }
        }
        None
    }

    /// The close-and-wait tick: once every terminal left the inventory
    /// (or stopped living), submit the git removal; past the deadline,
    /// surface the retry line and disarm the deadline — a timed-out wait
    /// removes nothing until the user presses Enter again. Runs on the
    /// armed deadline and on every publish.
    pub(super) fn tick_worktree_remove(&mut self, now: Instant) {
        let Some(wait) = &self.worktree_remove_wait else {
            return;
        };
        if !matches!(self.worktree, Some(WorktreeOverlay::Remove(_))) {
            self.worktree_remove_wait = None;
            return;
        }
        // Timed out: the user's Enter decides.
        let Some(deadline) = wait.deadline else {
            return;
        };
        if self.worktree_wait_settled() {
            self.worktree_remove_wait = None;
            self.submit_worktree_remove_git();
        } else if now >= deadline
            && let Some(WorktreeOverlay::Remove(remove)) = &mut self.worktree
        {
            remove.removing = false;
            remove.error = Some(
                "The space's terminals haven't stopped yet. Press Enter to check again.".into(),
            );
            if let Some(wait) = &mut self.worktree_remove_wait {
                wait.deadline = None;
            }
            self.sched.mark_dirty(now);
        }
    }

    /// The close succeeded and every close-and-wait address left the
    /// inventory (or stopped living).
    fn worktree_wait_settled(&self) -> bool {
        self.worktree_remove_wait.as_ref().is_some_and(|wait| {
            wait.closed
                && !wait.addresses.iter().any(|id| {
                    self.view
                        .inventory
                        .get(id)
                        .is_some_and(|t| t.state == "live")
                })
        })
    }

    /// Request `seq` succeeded: when it is the wait's close, the wait may
    /// now settle.
    pub(super) fn on_worktree_close_done(&mut self, seq: u64) {
        let Some(wait) = &mut self.worktree_remove_wait else {
            return;
        };
        if wait.close_seq == seq {
            wait.closed = true;
            self.tick_worktree_remove(Instant::now());
        }
    }

    /// The checkout was removed: close the overlay. The Close action's
    /// fallback already moved the focus.
    pub(super) fn on_worktree_removed(&mut self, core: &str) {
        if self.worktree_outcome_stale(core) {
            return;
        }
        self.dismiss_worktree();
    }

    /// Risk appeared since the overlay opened: show the new warnings and
    /// ask for consent again (herdr-app).
    pub(super) fn on_worktree_remove_changed(
        &mut self,
        core: &str,
        dirty: bool,
        unpushed: Vec<String>,
        submodules: usize,
    ) {
        if self.worktree_outcome_stale(core) {
            return;
        }
        if let Some(WorktreeOverlay::Remove(remove)) = &mut self.worktree {
            remove.dirty = dirty;
            remove.unpushed = unpushed;
            remove.submodules = submodules;
            // New warnings: the next frame must show them before Enter
            // can consent to them.
            self.worktree_hits.confirm_visible = false;
            remove.force_confirmation = remove.dirty || !remove.unpushed.is_empty();
            remove.removing = false;
            remove.error =
                Some("It changed since this opened. Enter again removes it anyway.".into());
        }
    }

    /// A failed git removal: a dirty refusal escalates to the force
    /// confirmation (the reference's `dirty_worktree_requires_force`),
    /// anything else lands in the error line.
    pub(super) fn on_worktree_remove_error(&mut self, error: &str) {
        if let Some(WorktreeOverlay::Remove(remove)) = &mut self.worktree {
            remove.removing = false;
            if crate::worktree::is_dirty_remove_error(error) && !remove.force_confirmation {
                remove.force_confirmation = true;
                remove.error = None;
                // The button text changed: the next frame must show it
                // before Enter can confirm.
                self.worktree_hits.confirm_visible = false;
            } else {
                remove.error = Some(error.to_owned());
            }
        }
    }
}
