use super::{ContextMenu, ContextMenuAction, ContextMenuTarget};

fn labels(menu: &ContextMenu) -> Vec<&'static str> {
    menu.items().iter().map(|item| item.label).collect()
}

fn menu(target: ContextMenuTarget) -> ContextMenu {
    ContextMenu {
        target,
        x: 4,
        y: 4,
        highlighted: 0,
    }
}

#[test]
fn workspace_items_match_reference() {
    // Non-git workspace: rename/close only.
    let plain = menu(ContextMenuTarget::Workspace {
        workspace_id: "s".into(),
        is_git: false,
        is_linked_worktree: false,
        has_worktree_children: false,
        close_group: false,
        collapsed: false,
    });
    assert_eq!(labels(&plain), ["Rename", "Close"]);
    // A git checkout without worktree children gains the worktree rows.
    let git = menu(ContextMenuTarget::Workspace {
        workspace_id: "s".into(),
        is_git: true,
        is_linked_worktree: false,
        has_worktree_children: false,
        close_group: false,
        collapsed: false,
    });
    assert_eq!(
        labels(&git),
        ["Rename", "Close", "New worktree", "Open worktree..."]
    );
    let linked = menu(ContextMenuTarget::Workspace {
        workspace_id: "s".into(),
        is_git: true,
        is_linked_worktree: true,
        has_worktree_children: false,
        close_group: false,
        collapsed: false,
    });
    assert_eq!(
        labels(&linked),
        ["Rename", "Close", "Delete worktree checkout..."]
    );
    let parent = menu(ContextMenuTarget::Workspace {
        workspace_id: "s".into(),
        is_git: true,
        is_linked_worktree: false,
        has_worktree_children: true,
        close_group: true,
        collapsed: true,
    });
    assert_eq!(
        labels(&parent),
        [
            "Rename",
            "Close group",
            "New worktree",
            "Open worktree...",
            "Expand"
        ]
    );
    // Official core grouped parent: ToggleGroup works without core-only git stubs.
    let probe_parent = menu(ContextMenuTarget::Workspace {
        workspace_id: "s".into(),
        is_git: false,
        is_linked_worktree: false,
        has_worktree_children: true,
        close_group: false,
        collapsed: false,
    });
    assert_eq!(labels(&probe_parent), ["Rename", "Close", "Collapse"]);
}

#[test]
fn tab_items_match_reference() {
    let tab = menu(ContextMenuTarget::Tab {
        tab_id: "t".into(),
        workspace_id: "s".into(),
    });
    assert_eq!(labels(&tab), ["New tab", "Rename", "Close"]);
}

#[test]
fn pane_items_match_reference() {
    let pane = menu(ContextMenuTarget::Pane {
        pane_id: "p".into(),
        workspace_id: "s".into(),
        source_pane_id: None,
        has_manual_label: false,
        right_click_passthrough: false,
        hibernated: None,
        select_reporting_panes: false,
    });
    assert_eq!(
        labels(&pane),
        [
            "Rename pane",
            "Split right",
            "Split down",
            "Zoom",
            "Send right-clicks to pane",
            "Select text with plain left drag",
            "Close pane",
        ]
    );
    let full = menu(ContextMenuTarget::Pane {
        pane_id: "p".into(),
        workspace_id: "s".into(),
        source_pane_id: Some("q".into()),
        has_manual_label: true,
        right_click_passthrough: true,
        hibernated: None,
        select_reporting_panes: true,
    });
    assert_eq!(
        labels(&full),
        [
            "Rename pane",
            "Clear pane name",
            "Swap with focused pane",
            "Split right",
            "Split down",
            "Zoom",
            "Use Herdr right-click menu",
            "Send plain left drags to pane",
            "Close pane",
        ]
    );
}

#[test]
fn machine_items_are_the_hc_tui_extension() {
    let local = menu(ContextMenuTarget::Machine {
        name: None,
        connected: true,
        can_log_in: true,
    });
    assert_eq!(labels(&local), ["New workspace", "Add machine"]);
    let connected = menu(ContextMenuTarget::Machine {
        name: Some("host-a".into()),
        connected: true,
        can_log_in: true,
    });
    assert_eq!(
        labels(&connected),
        ["New workspace", "Rename machine", "Remove machine"]
    );
    // A disconnected machine offers Connect and Log in, and cannot create
    // a workspace.
    let offline = menu(ContextMenuTarget::Machine {
        name: Some("host-a".into()),
        connected: false,
        can_log_in: true,
    });
    assert_eq!(
        labels(&offline),
        ["Connect", "Log in", "Rename machine", "Remove machine"]
    );
}

#[test]
fn context_menu_uses_rounded_frame_and_toggleable_shadow() {
    use super::render_context_menu_with_shadow;
    use crate::chrome::palette::Palette;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    let palette = Palette::catppuccin();
    let shadow_bg = palette.elevation().shadow.expect("rgb shadow");
    let m = menu(ContextMenuTarget::Tab {
        tab_id: "t".into(),
        workspace_id: "s".into(),
    });
    let area = Rect::new(0, 0, 40, 12);
    let mut with_shadow = Buffer::empty(area);
    with_shadow.set_style(area, Style::default().bg(palette.panel_bg));
    assert!(render_context_menu_with_shadow(&mut with_shadow, &m, &palette, true).is_some());
    assert_eq!(with_shadow[(m.x, m.y)].symbol(), "╭");
    assert_eq!(with_shadow[(m.x + 1, m.y + 5)].bg, shadow_bg);

    let mut no_shadow = Buffer::empty(area);
    no_shadow.set_style(area, Style::default().bg(palette.panel_bg));
    assert!(render_context_menu_with_shadow(&mut no_shadow, &m, &palette, false).is_some());
    assert_eq!(no_shadow[(m.x, m.y)].symbol(), "╭");
    assert_eq!(no_shadow[(m.x + 1, m.y + 5)].bg, palette.panel_bg);
}

#[test]
fn agent_menu_pin_item_respects_pin_state() {
    use super::super::snapshot::ClientEndpointId;
    let base = menu(ContextMenuTarget::Agent {
        endpoint_id: ClientEndpointId::Local,
        pane_id: "t1".into(),
        hibernated: false,
        pin_state: None,
    });
    assert!(!labels(&base).contains(&"Pin agent"));
    assert!(!labels(&base).contains(&"Unpin agent"));

    let unpinned = menu(ContextMenuTarget::Agent {
        endpoint_id: ClientEndpointId::Local,
        pane_id: "t1".into(),
        hibernated: false,
        pin_state: Some(false),
    });
    assert_eq!(labels(&unpinned).last().copied(), Some("Pin agent"));
    assert_eq!(
        unpinned.items().last().unwrap().action,
        ContextMenuAction::TogglePinAgent
    );

    let pinned = menu(ContextMenuTarget::Agent {
        endpoint_id: ClientEndpointId::Local,
        pane_id: "t1".into(),
        hibernated: false,
        pin_state: Some(true),
    });
    assert_eq!(labels(&pinned).last().copied(), Some("Unpin agent"));
    assert_eq!(
        pinned.items().last().unwrap().action,
        ContextMenuAction::TogglePinAgent
    );
}
