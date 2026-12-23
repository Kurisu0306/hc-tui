//! Read-only application tests and shared fixtures.
mod agent_fixtures;
mod agent_fold_swallow;
mod agent_folds;
mod branch_probe;
mod branch_probe_counts;
mod branch_probe_lanes;
mod branch_probe_support;
mod branch_probe_worktree;
mod cases_1;
mod cases_2;
mod command_env;
mod default_workspace;
mod docker_endpoint;
mod empty_core_workspace;
mod endpoint_nav;
mod endpoint_nav_b;
mod endpoint_reveal;
mod file_preview;
mod file_preview_audio;
mod file_preview_html;
mod float_draw;
mod float_mouse;
mod float_size;
mod float_size_wire;
mod float_takeover;
mod floats;
mod floats_lifecycle;
mod focus_request;
mod focus_request_gates;
mod focus_request_reconnect;
mod global_menu;
mod host_images;
mod hyperlinks;
mod image_paste;
mod image_paste_off_loop;
mod image_paste_upload;
mod install_card;
mod keep_folder;
mod layout;
mod layout_regressions;
mod lifecycle_banner;
mod live_folder;
mod m3a;
mod m3a_review;
mod m4s1;
mod m4s2;
mod m4s2_b;
mod m4s3;
mod m4s4;
mod m4s5;
mod machine_badges;
mod machine_login_menu;
mod machine_new_workspace;
mod machine_placeholder;
mod machines_login;
mod machines_network;
mod machines_popup;
mod mouse_selection;
mod narrow;
mod navigator_waiting;
mod observer_policy_tests;
mod page_keys;
mod pane_cache;
mod pane_exit_focus;
mod peek_keep;
mod popup_text_commit;
mod preferences;
mod reload;
mod remote_children;
mod reveal_focus;
mod review_regressions;
mod shared_rpc;
mod shift_selection;
mod sidebar_compact;
mod sidebar_compact_captures;
mod sidebar_compact_rows;
mod sidebar_helper_fold_reveal;
mod sidebar_helper_folds;
mod sidebar_pinned_agents;
mod sidebar_rail;
mod sidebar_rail_captures;
mod sidebar_rail_interactions;
mod sidebar_space_marks;
mod sidebar_space_marks_captures;
mod sidebar_space_marks_matrix;
mod sidebar_tab_rows;
mod sidebar_tab_rows_collapse;
mod sidebar_tab_rows_focus;
mod sidebar_tab_rows_short;
mod sidebar_tab_rows_worktree;
mod size_notice_retarget;
mod sync_output;
mod update_card;
mod update_source;
mod version_badge;
mod view_sync;
mod waiting;
mod waiting_layers;
mod waiting_working;
mod waiting_working_alerts;
mod worker_fixture;
mod worker_keep;
mod worker_popup;
mod worker_popup_folds;
mod worker_popup_keys;
mod worker_popup_life;
mod worker_popup_nav;
mod worker_popup_open;
mod worker_status;
mod workspace_rename_dialog;
mod worktree;
mod worktree_modal;
mod worktree_remove;
mod worktree_remove_fixture;
mod worktree_remove_guard;
mod worktree_remove_round3;

use super::*;
use ratatui::backend::TestBackend;

struct FailBackend;
impl Backend for FailBackend {
    type Error = std::io::Error;
    fn draw<'a, I>(&mut self, _c: I) -> std::io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        Err(std::io::Error::other("draw exploded"))
    }
    fn hide_cursor(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn show_cursor(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn get_cursor_position(&mut self) -> std::io::Result<ratatui::layout::Position> {
        Ok((0, 0).into())
    }
    fn set_cursor_position<P: Into<ratatui::layout::Position>>(
        &mut self,
        _p: P,
    ) -> std::io::Result<()> {
        Ok(())
    }
    fn clear(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn clear_region(&mut self, _: ratatui::backend::ClearType) -> std::io::Result<()> {
        Ok(())
    }
    fn size(&self) -> std::io::Result<ratatui::layout::Size> {
        Ok((80, 24).into())
    }
    fn window_size(&mut self) -> std::io::Result<ratatui::backend::WindowSize> {
        Ok(ratatui::backend::WindowSize {
            columns_rows: (80, 24).into(),
            pixels: (800, 480).into(),
        })
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl crate::ansi::FrameCursor for FailBackend {}

/// A backend whose frames never reach the terminal: `emitted` is always
/// false, the way `AnsiBackend` reports an identical-frame skip.
struct QuietBackend;
impl Backend for QuietBackend {
    type Error = std::io::Error;
    fn draw<'a, I>(&mut self, _c: I) -> std::io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        Ok(())
    }
    fn hide_cursor(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn show_cursor(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn get_cursor_position(&mut self) -> std::io::Result<ratatui::layout::Position> {
        Ok((0, 0).into())
    }
    fn set_cursor_position<P: Into<ratatui::layout::Position>>(
        &mut self,
        _p: P,
    ) -> std::io::Result<()> {
        Ok(())
    }
    fn clear(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn clear_region(&mut self, _: ratatui::backend::ClearType) -> std::io::Result<()> {
        Ok(())
    }
    fn size(&self) -> std::io::Result<ratatui::layout::Size> {
        Ok((80, 24).into())
    }
    fn window_size(&mut self) -> std::io::Result<ratatui::backend::WindowSize> {
        Ok(ratatui::backend::WindowSize {
            columns_rows: (80, 24).into(),
            pixels: (800, 480).into(),
        })
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl crate::ansi::FrameCursor for QuietBackend {
    fn emitted(&self) -> bool {
        false
    }
}

fn app() -> App {
    let (accepted, _rx) = mpsc::channel(1);
    let (rpc, sub) = crate::testcore::openers(accepted);
    let watcher = Watcher::with_openers(
        rpc,
        sub,
        hc_proto::watch::WatchParams {
            traversal: Some(crate::project::agent_traversal),
            ..hc_proto::watch::WatchParams::default()
        },
    );
    let open: OpenAttach = Arc::new(|_| unreachable!("no attach in this test"));
    let config = crate::config::Config::default();
    let live = config.live_keybinds();
    let shell = crate::chrome::ClientShellConfig::from_config(
        &config,
        None,
        None,
        std::path::PathBuf::new(),
    );
    App::new(watcher, open, live, shell, Arc::new(Probe::default()))
}

fn app_with_spaces(spaced: &[(&str, &str)]) -> App {
    let tabbed: Vec<(&str, &str, &str)> = spaced
        .iter()
        .map(|(a, space)| (*a, *space, "tab"))
        .collect();
    app_with_tabs(&tabbed)
}

fn app_with_tabs(tabbed: &[(&str, &str, &str)]) -> App {
    let mut app = app();
    let terms: Vec<_> = tabbed
        .iter()
        .enumerate()
        .map(|(i, (a, space, tab))| {
            let mut t = crate::sidebar::fixture::term(a);
            t.pid = Some(1);
            t.created_ms = i as u64;
            t.labels.insert("herdr.space".into(), (*space).into());
            t.labels.insert("herdr.tab".into(), (*tab).into());
            t
        })
        .collect();
    let mut view = View {
        link: hc_proto::watch::Link::Online,
        rpc: hc_proto::watch::Link::Online,
        core: Some(hc_proto::hello::CoreInfo {
            id: "id-host-a".into(),
            name: "host-a".into(),
            hostname: None,
        }),
        machines: Some(vec![]),
        ..Default::default()
    };
    view.inventory_mut().replace(1, terms);
    app.view = view;
    app.refresh_projection();
    app
}

/// A focused live agent on an Online view: `address` in space-a/tab-a,
/// word `idle`, `turn` — the core id the fake wires answer as.
fn publish_agent(app: &mut App, address: &str, turn: u64) {
    let mut term = crate::sidebar::fixture::agent(address, "idle");
    term.labels.insert("herdr.space".into(), "space-a".into());
    term.labels.insert("herdr.tab".into(), "tab-a".into());
    term.turn = turn;
    app.view = crate::sidebar::fixture::view(vec![term], vec![]);
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    app.focused = Some(address.into());
    app.reconcile_published_view();
}

fn app_with(addresses: &[&str]) -> App {
    let spaced: Vec<(&str, String)> = addresses
        .iter()
        .map(|a| (*a, format!("space-{a}")))
        .collect();
    let pairs: Vec<(&str, &str)> = spaced.iter().map(|(a, s)| (*a, s.as_str())).collect();
    app_with_spaces(&pairs)
}

fn draw_to(app: &mut App, w: u16, h: u16) -> ratatui::backend::TestBackend {
    let backend = TestBackend::new(w, h);
    let mut term = Terminal::new(backend).unwrap();
    term.draw(|f| draw::draw(app, f, Instant::now())).unwrap();
    term.backend().clone()
}

fn screen_lines(b: &TestBackend) -> Vec<String> {
    let (w, h) = (b.size().unwrap().width, b.size().unwrap().height);
    let buf = b.buffer();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

// ---- Migrated draw/selection semantics (from the retired
// tests/snapshots.rs + selection tests) — asserted through the real
// `draw` path and projection, not the removed row model. ----

fn app_with_terms(terms: Vec<hc_proto::terminal::Terminal>) -> App {
    let mut app = app();
    let mut view = hc_proto::watch::View {
        link: hc_proto::watch::Link::Online,
        rpc: hc_proto::watch::Link::Online,
        core: Some(hc_proto::hello::CoreInfo {
            id: "id-host-a".into(),
            name: "host-a".into(),
            hostname: None,
        }),
        machines: Some(vec![]),
        ..Default::default()
    };
    view.inventory_mut().replace(1, terms);
    app.view = view;
    app.refresh_projection();
    app
}

fn term_key(key: hc_vt::Key, mods: hc_vt::Mods, action: hc_vt::Action) -> input::TerminalKey {
    input::TerminalKey::new(hc_vt::KeyInput { key, mods, action })
}
