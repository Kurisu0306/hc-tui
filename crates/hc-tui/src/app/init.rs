use super::*;

/// The remote machines' saved sets, as the per-endpoint map the render
/// state looks them up in. An entry with no machine name is dropped.
fn remote_sets(
    saved: Vec<crate::preferences::ClientRemoteCollapsedGroups>,
) -> std::collections::HashMap<ClientEndpointId, std::collections::HashSet<String>> {
    let mut sets = std::collections::HashMap::new();
    for saved in saved {
        if saved.profile_id.is_empty() {
            continue;
        }
        sets.entry(ClientEndpointId::Remote(saved.profile_id))
            .or_insert_with(std::collections::HashSet::new)
            .extend(saved.collapsed_groups);
    }
    sets
}

impl App {
    /// An app over `watcher` (already watching) and `open` for attaches.
    pub fn new(
        watcher: Watcher,
        open: OpenAttach,
        live: crate::config::LiveKeybindConfig,
        shell: ClientShellConfig,
        probe: Arc<Probe>,
    ) -> App {
        let (pane_tx, pane_rx) = mpsc::channel(64);
        let (seen_tx, seen_req_rx) = mpsc::channel(64);
        let (seen_res_tx, seen_rx) = mpsc::channel(64);
        let (waiting_tx, waiting_req_rx) = mpsc::channel(8);
        let (waiting_res_tx, waiting_rx) = mpsc::channel(64);
        let (image_read_done_tx, image_read_done_rx) = mpsc::channel(8);
        let (update_tx, update_rx) = mpsc::channel(16);
        let (file_preview_tx, file_preview_req_rx) = mpsc::channel(8);
        let (file_preview_res_tx, file_preview_rx) = mpsc::channel(8);
        let view = View::default();
        let projection = crate::project::project_with_options(
            &view,
            None,
            crate::structure::ReadOptions {
                nest_workers: shell.nest_worker_terminals,
            },
        );
        // Saved per-endpoint chrome choices win over config; each
        // `Some` also marks its manual flag so a reload keeps it —
        // the reference's `ClientShellState::new` preference block.
        let preferences = shell.preferences.clone();
        let sidebar_collapsed = preferences
            .sidebar_collapsed
            .unwrap_or(shell.sidebar_start_collapsed);
        let (min_width, max_width) = crate::config::validated_sidebar_bounds(
            shell.sidebar_min_width,
            shell.sidebar_max_width,
        )
        .unwrap_or((18, 36));
        let sidebar_width = preferences
            .sidebar_width
            .unwrap_or(shell.sidebar_width)
            .clamp(min_width, max_width);
        let sidebar_section_split = preferences
            .sidebar_section_split
            .filter(|split| split.is_finite())
            .map(|split| split.clamp(0.1, 0.9))
            .unwrap_or(0.5);
        let mut shell = shell;
        let select_reporting_panes_manual = preferences.select_reporting_panes.is_some();
        if let Some(select_reporting_panes) = preferences.select_reporting_panes {
            shell.select_reporting_panes = select_reporting_panes;
        }
        if let Some(sort) = preferences.agent_panel_sort {
            shell.agent_panel_sort = sort;
        }
        let remote_collapsed_groups = remote_sets(preferences.remote_collapsed_groups);
        let remote_collapsed_agent_spaces = remote_sets(preferences.remote_collapsed_agent_spaces);
        let remote_expanded_agent_helpers = remote_sets(preferences.remote_expanded_agent_helpers);
        let remote_pinned_agents = remote_sets(preferences.remote_pinned_agents);
        let collapsed_groups = preferences
            .collapsed_groups
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        let collapsed_agent_spaces = preferences
            .collapsed_agent_spaces
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        let expanded_agent_helpers = preferences
            .expanded_agent_helpers
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        let agent_idle_group_expanded = preferences.agent_idle_group_expanded;
        let pinned_agents = preferences
            .pinned_agents
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        let agent_pinned_group_expanded = preferences.agent_pinned_group_expanded;
        let mut collapsed_endpoints = preferences
            .collapsed_endpoints
            .into_iter()
            .filter(|name| !name.is_empty())
            .map(ClientEndpointId::Remote)
            .collect::<std::collections::HashSet<_>>();
        if preferences.local_endpoint_collapsed {
            collapsed_endpoints.insert(ClientEndpointId::Local);
        }
        let sidebar_collapsed_manual = preferences.sidebar_collapsed.is_some();
        let sidebar_width_manual = preferences.sidebar_width.is_some();
        let sidebar_section_split_manual = preferences.sidebar_section_split.is_some();
        let agent_panel_sort_manual = preferences.agent_panel_sort.is_some();
        let mouse_capture = shell.mouse_capture;
        let mut pane = pane::Pane::new(pane_tx.clone(), open.clone());
        pane.set_scrollback_bytes(shell.scrollback_limit_bytes);
        // No kitty graphics here: the startup probe is still unanswered, so
        // programs must see a terminal without image support until the
        // positive reply enables it on the live pane.
        pane.set_attach_history(shell.attach_history_lines);
        App {
            notice: None,
            core_start: None,
            update_check: None,
            update_latest: None,
            update_state: crate::update_state::UpdateCheckState::default(),
            update_state_path: None,
            update_toast_hit: ratatui::layout::Rect::default(),
            update_notes_fetching: false,
            notes_fetch: update_flow::default_notes_fetch(),
            update_tx,
            update_rx,
            update_modal: None,
            file_preview: None,
            file_preview_hits: Default::default(),
            file_preview_scroll_grab: None,
            file_preview_tx,
            file_preview_req_rx: Some(file_preview_req_rx),
            file_preview_res_tx,
            file_preview_rx,
            file_preview_task: None,
            file_preview_seq: 0,
            remote_core_target: None,
            open_external: Arc::new(crate::file_links::spawn_external_opener),
            audio_player_spawner: file_preview_player::default_audio_player_spawner(),
            preview_temp_files: Vec::new(),
            link_hover: None,
            install: None,
            install_generation: 0,
            seams: install_flow::default_seams(),
            restart_ready: None,
            restart: None,
            running_exe: None,
            install_source: crate::install_source::InstallSource::Direct,
            background_failure: None,
            next_tab_status: None,
            agent_age_refresh_at: None,
            last_window_title: None,
            take_control_hit: ratatui::layout::Rect::default(),
            watcher,
            pane,
            pane_rx,
            pane_tx,
            open_attach: open,
            observers: Default::default(),
            size_leases: Default::default(),
            observer_mru: Default::default(),
            layout_seen: None,
            sizing: sizing::SizingState::new(),
            focus_request_core_id: None,
            focus_request_doc: None,
            focus_request_initialized: false,
            last_applied_focus_id: None,
            operations: None,
            pending_actions: 0,
            default_workspace: Default::default(),
            layout_confirmed: None,
            prefix: input::Prefix::default(),
            mode: Mode::Normal,
            keyboard_locked: false,
            previous_pane: None,
            last_focus: None,
            dialog: None,
            dialog_hits: Default::default(),
            worktree: None,
            worktree_hits: Default::default(),
            worktree_pending: None,
            worktree_origin: None,
            actions_submitted: 0,
            actions_completed: 0,
            worktree_remove_wait: None,
            menu: None,
            global_menu: None,
            machines: None,
            machine_login: None,
            right_click_panes: Default::default(),
            help: false,
            mobile_switcher_suspended: false,
            help_state: crate::chrome::help::HelpState::default(),
            help_hits: crate::chrome::help::HelpRender::default(),
            help_scroll_grab: None,
            navigator: None,
            navigator_hits: crate::chrome::navigator_render::NavigatorRender::default(),
            settings: None,
            settings_hits: crate::chrome::settings_render::SettingsRender::default(),
            popup: None,
            popup_pending: None,
            command_overlay: None,
            peek: None,
            sched: sched::Scheduler::default(),
            pace_vscode: false,
            graphics: crate::kitty_graphics::HostGraphics::default(),
            graphics_frame: Vec::new(),
            graphics_occlusion: crate::kitty_graphics::Occlusion::default(),
            focused: None,
            before_navigate: None,
            live,
            shell,
            projection,
            navigate_target: None,
            shell_state: ShellState {
                collapsed_endpoints,
                collapsed_groups,
                remote_collapsed_groups,
                collapsed_agent_spaces,
                remote_collapsed_agent_spaces,
                expanded_agent_helpers,
                remote_expanded_agent_helpers,
                agent_idle_group_expanded,
                pinned_agents,
                remote_pinned_agents,
                agent_pinned_group_expanded,
                sidebar_collapsed,
                sidebar_section_split,
                ..ShellState::default()
            },
            sidebar_width,
            sidebar_width_manual,
            sidebar_collapsed_manual,
            select_reporting_panes_manual,
            sidebar_section_split_manual,
            agent_panel_sort_manual,
            chrome_drag: None,
            pane_mouse_gesture: None,
            selection: None,
            copy_mode: None,
            popup_selection: None,
            popup_gesture: None,
            word_selection: None,
            selection_autoscroll: None,
            selection_autoscroll_deadline: None,
            selection_highlight_clear_deadline: None,
            copy_feedback: None,
            copy_feedback_deadline: None,
            last_pane_click: None,
            workspace_press: None,
            tab_press: None,
            tab_drag_index: None,
            tab_dragged: false,
            interaction_core: None,
            last_divider_click: None,
            image_paste_remote: false,
            image_paste_over_ssh: false,
            image_paste_suppress: Default::default(),
            popup_key_suppress: Default::default(),
            floats: Default::default(),
            image_paste_reader: Arc::new(crate::clipboard::read_clipboard_image),
            image_drop_reader: Arc::new(crate::clipdrop::read_image_file),
            image_read: None,
            image_read_seq: 0,
            image_read_task: None,
            image_read_done_tx,
            image_read_done_rx,
            image_read_hold: std::time::Duration::from_secs(3),
            image_read_replay: false,
            hit_map: ShellHitMap::default(),
            frame_hyperlinks: crate::hyperlinks::ScreenHyperlinks::default(),
            emitted_hyperlinks: crate::hyperlinks::ScreenHyperlinks::default(),
            open_url: Arc::new(crate::hyperlinks::open_url),
            host_reports_all_keys: false,
            host_reports_key_releases: false,
            host_erase_is_ctrl_h: false,
            probe_keyboard_flags: None,
            probe_device_attributes: false,
            host_kitty_graphics: None,
            kitty_graphics_unsupported_notified: false,
            host_sgr_pixel_mouse: None,
            host_pixel_mouse_active: false,
            host_mouse_capture_active: mouse_capture,
            host_mouse_pixels: None,
            host_appearance: None,
            host_appearance_explicit: false,
            host_control: Box::new(|_| Ok(())),
            pane_leases: KeyLeases::default(),
            next_dispatch_id: 1,
            view,
            project_cache: Default::default(),
            seen: 0,
            area: (80, 24),
            want_cursor: draw::CursorWish {
                pos: None,
                anchor: None,
                shape: hc_vt::CursorShape::Default,
                blinking: true,
            },
            last_visible_cursor: None,
            quitting: false,
            host_facts: crate::host::HostFacts::default(),
            presentation: presentation::Presentation::default(),
            notifications: notifications::Notifications::default(),
            notifications_seeded: false,
            notification_hit: ratatui::layout::Rect::default(),
            notify_backend: crate::terminal_notify::detect_backend(),
            in_tmux: crate::terminal_notify::in_tmux(),
            seen_looked: Default::default(),
            seen_inflight: Default::default(),
            seen_tx,
            seen_res_tx,
            seen_rx,
            seen_req_rx: Some(seen_req_rx),
            seen_task: None,
            waiting: Default::default(),
            waiting_tx,
            waiting_res_tx,
            waiting_rx,
            waiting_req_rx: Some(waiting_req_rx),
            waiting_task: None,
            waiting_due: None,
            branch: branch_probe::BranchProbe::new(),
            reap_tx: None,
            reap_task: None,
            reaped_exited: Default::default(),
            outer_focused: None,
            probe,
        }
    }

    /// A pane wired to this app: the shared event channel, the attach
    /// opener, the probed host facts and the `[advanced]` budgets. Every
    /// pane the app owns — focused, cached observer, popup, peek, float,
    /// size lease — is born here so no site can forget them.
    ///
    /// Inline images are off: popups, floats and size leases never draw
    /// them, so their programs must not be told images work.
    pub(crate) fn new_pane(&self) -> pane::Pane {
        let mut pane = pane::Pane::new(self.pane_tx.clone(), self.open_attach.clone());
        pane.set_host_facts(self.host_facts.clone());
        pane.set_scrollback_bytes(self.shell.scrollback_limit_bytes);
        pane.set_attach_history(self.shell.attach_history_lines);
        pane
    }

    /// A pane that sits in the tiled layout, where inline images are drawn:
    /// it advertises image support only when the app would also emit it —
    /// the setting and a positive host probe.
    pub(crate) fn new_tiled_pane(&self) -> pane::Pane {
        let mut pane = self.new_pane();
        pane.set_kitty_graphics(self.host_graphics_enabled());
        pane
    }
}
