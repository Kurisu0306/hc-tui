//! Overlay composition and host-cursor resolution — everything that
//! paints over the pane surfaces after their cells land: the mode bar,
//! mobile switcher, help/diagnostic/feedback cards, popups, notices,
//! navigator, settings, dialogs and the context menu. Returns the mode
//! bar's rect plus whether *any* overlay painted, so the wide-tail
//! marking pass knows whether the cached pane interiors may be skipped.

use super::*;
use crate::chrome::popup_frame::{cover_popup, cover_popup_start};

/// Draws every overlay over the pane surfaces, resolves `want_cursor`
/// and returns the mode bar rect and the any-overlay-painted flag.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_overlays_and_cursor(
    app: &mut App,
    buf: &mut Buffer,
    area: Rect,
    layout: &crate::chrome::snapshot::ClientShellLayout,
    inner: Rect,
    _now: Instant,
    cursor: CursorWish,
    pane_overlay_flatten: bool,
    occlusion: &mut crate::kitty_graphics::Occlusion,
) -> (Option<Rect>, bool) {
    let mut overlay_painted = false;
    if pane_overlay_flatten {
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
    }
    let mode_bar_area = if layout.mobile_header.is_empty()
        && app.shell.tab_bar_position == crate::config::TabBarPositionConfig::Bottom
        && !layout.tab_bar.is_empty()
    {
        layout.tab_bar
    } else {
        layout.pane_surface
    };
    let mobile_navigate = !layout.mobile_header.is_empty() && app.mode == Mode::Navigate;
    // Source suppresses the mode bar while any overlay is open, including
    // the context menu — Navigate can be the mode underneath it.
    let mode_bar = if app.help
        || app.file_preview.is_some()
        || app.dialog.is_some()
        || app.worktree.is_some()
        || app.menu.is_some()
        || app.global_menu.is_some()
        || app.machines.is_some()
        || app.navigator.is_some()
        || app.settings.is_some()
        || app.update_modal.is_some()
        || mobile_navigate
    {
        None
    } else {
        crate::chrome::modebar::render_mode_bar(
            buf,
            mode_bar_area,
            match app.mode {
                Mode::Normal if app.prefix.armed() => {
                    crate::chrome::modebar::ClientShellMode::Prefix
                }
                Mode::Normal => crate::chrome::modebar::ClientShellMode::Terminal,
                Mode::Navigate => crate::chrome::modebar::ClientShellMode::Navigate,
                Mode::Copy => crate::chrome::modebar::ClientShellMode::Copy,
                Mode::Resize => crate::chrome::modebar::ClientShellMode::Resize,
            },
            app.keyboard_locked,
            app.copy_mode.as_ref(),
            None,
            app.update_ready_version().is_some(),
            app.restart_ready.is_some(),
            &app.live,
            &app.shell.palette,
        )
        .or_else(|| {
            if app.popup.is_none()
                && app.peek.is_none()
                && let Some(hover) = app.link_hover.as_ref()
            {
                crate::chrome::file_preview::render_link_hover_bar(
                    buf,
                    layout.pane_surface,
                    &hover.label,
                    hover.hint,
                    &app.shell.palette,
                )
            } else {
                None
            }
        })
    };
    if mode_bar == Some(layout.tab_bar) {
        app.hit_map.tabs.clear();
        app.hit_map.new_tab = Rect::default();
        app.hit_map.tab_scroll_left = Rect::default();
        app.hit_map.tab_scroll_right = Rect::default();
    }
    // The mobile switcher IS the Navigate surface under the threshold —
    // `composition.rs` renders it over the whole frame, rebuilding the
    // wire frame as ratatui cells (dropping extended underline bits).
    if layout.mobile_header.height > 0
        && app.mode == Mode::Navigate
        && !app.mobile_switcher_suspended
    {
        overlay_painted = true;
        occlusion.cover(area);
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        crate::chrome::mobile_switcher::render_mobile_switcher(
            buf,
            area,
            &app.projection.snapshot,
            &app.projection.endpoints,
            &app.projection.active_endpoint_id,
            &app.shell,
            app.navigate_target.as_ref(),
            crate::chrome::agent_folds::AgentFolds {
                local: &app.shell_state.collapsed_agent_spaces,
                remote: &app.shell_state.remote_collapsed_agent_spaces,
                expanded_helpers_local: &app.shell_state.expanded_agent_helpers,
                expanded_helpers_remote: &app.shell_state.remote_expanded_agent_helpers,
                idle_expanded: app.shell_state.agent_idle_group_expanded.unwrap_or(false),
                pinned_local: &app.shell_state.pinned_agents,
                pinned_remote: &app.shell_state.remote_pinned_agents,
                pinned_expanded: app.shell_state.agent_pinned_group_expanded.unwrap_or(true),
                filter: app
                    .shell_state
                    .agent_panel_filter
                    .as_ref()
                    .filter(|_| !app.shell.compact_sidebar),
            },
            &mut app.shell_state.mobile_switcher_scroll,
            &mut app.shell_state.reveal_mobile_workspace,
            &mut app.hit_map,
        );
    }
    app.help_hits = if app.help {
        overlay_painted = true;
        // Source overlays reconstruct the wire frame as ratatui cells first
        // (wire.rs u16_to_modifier drops extended underline bits) before
        // dimming the backdrop via `popup_frame`.
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        crate::chrome::popup_frame::dim_backdrop(
            buf,
            &app.shell.palette,
            app.shell.popup_backdrop,
            None,
        );
        crate::chrome::help::render_help_overlay_with_shadow(
            buf,
            &app.help_state,
            &app.live,
            &app.shell.palette,
            app.shell.popup_shadow,
        )
        .unwrap_or_default()
    } else {
        crate::chrome::help::HelpRender::default()
    };
    cover_popup(occlusion, app.help_hits.area, buf.area, &app.shell);
    let mut config_covered = Vec::new();
    if let Some(diagnostic) = app.shell.startup_config_diagnostic.as_deref() {
        overlay_painted = true;
        // The reference composes the diagnostic card through the ratatui
        // rebuild, dropping extended underline bits first.
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        let diagnostic_area = if layout.mobile_header.is_empty() {
            area
        } else {
            layout.pane_surface
        };
        crate::chrome::config_diagnostic::render(
            buf,
            diagnostic_area,
            diagnostic,
            &app.shell.palette,
            |rect| config_covered.push(rect),
        );
        for rect in &config_covered {
            occlusion.cover(*rect);
        }
    }
    // `composition.rs`: the active remote machine's lifecycle banner sits
    // under the config diagnostic, below the mobile header (the mobile
    // switcher draws it on its third row).
    let switcher = layout.mobile_header.height > 0
        && app.mode == Mode::Navigate
        && !app.mobile_switcher_suspended;
    let banner_covered = crate::app::notices::active_lifecycle_banner(
        app,
        buf,
        area,
        if switcher {
            2
        } else {
            u16::from(!config_covered.is_empty()) + layout.mobile_header.height
        },
    );
    overlay_painted |= !banner_covered.is_empty();
    occlusion.cover(banner_covered);
    // `composition.rs::restore_mode_bar`: the bar row is repainted over
    // the toast — save its cells, draw notices, then put them back.
    let mode_bar_cells: Vec<ratatui::buffer::Cell> = mode_bar
        .map(|bar| {
            (bar.x..bar.x + bar.width)
                .map(|x| buf[(x, bar.y)].clone())
                .collect()
        })
        .unwrap_or_default();
    // The `copied to clipboard` card sits under the popup and the
    // notices — the reference composes it after its toast and before
    // the popup. The notification hit from the last frame is the toast
    // it must not overlap.
    if let Some(feedback) = app.copy_feedback.as_ref() {
        overlay_painted = true;
        // Same ratatui rebuild as the other overlays: extended underline
        // bits drop before the card paints.
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        let feedback_area = if layout.mobile_header.is_empty() {
            layout.pane_surface
        } else {
            area
        };
        let base = u16::from(!config_covered.is_empty());
        let offset = crate::chrome::copy_feedback::copy_feedback_offset_for_toast(
            feedback_area,
            &feedback.message,
            base,
            app.shell.clipboard_toast_position,
            app.notification_hit,
        );
        let rect = crate::chrome::copy_feedback::render_copy_feedback_buffer(
            buf,
            feedback_area,
            &feedback.message,
            offset,
            app.shell.clipboard_toast_position,
            &app.shell.palette,
        );
        occlusion.cover(rect);
    }
    overlay_painted |= app.popup.is_some() || app.peek.is_some();
    app.draw_popups(buf, _now, occlusion);
    // herdr: the card sits below the diagnostic and the banner.
    let card_offset =
        (u16::from(!config_covered.is_empty()) + u16::from(!banner_covered.is_empty())).max(1);
    let notice_rect = crate::app::notices::render(app, buf, area, card_offset);
    overlay_painted |= !notice_rect.is_empty();
    occlusion.cover(notice_rect);
    if let Some(bar) = mode_bar {
        for (offset, cell) in mode_bar_cells.into_iter().enumerate() {
            *buf.cell_mut((bar.x + offset as u16, bar.y))
                .expect("bar cell") = cell;
        }
        occlusion.cover(bar);
    }
    // A popup owns the host cursor while open; `draw_popups` already
    // stored its surface-relative wish in `app.want_cursor`.
    if app.popup.is_none() {
        app.want_cursor = CursorWish {
            pos: cursor.pos.map(|(x, y)| (inner.x + x, inner.y + y)),
            anchor: cursor.anchor.map(|(x, y)| (inner.x + x, inner.y + y)),
            ..cursor
        };
    }
    if mode_bar.is_some_and(|bar| app.want_cursor.pos.is_some_and(|(_, y)| y == bar.y)) {
        app.want_cursor.pos = None;
        app.want_cursor.anchor = None;
        app.want_cursor.shape = CursorShape::Default;
    }
    if app.want_cursor.pos.is_some_and(|(x, y)| {
        config_covered
            .iter()
            .chain([&banner_covered])
            .any(|rect| rect.contains(ratatui::layout::Position::new(x, y)))
    }) {
        app.want_cursor.pos = None;
    }
    if let Some(cursor) = app.help_hits.cursor.as_ref() {
        app.want_cursor = CursorWish {
            pos: cursor.visible.then_some((cursor.x, cursor.y)),
            anchor: Some((cursor.x, cursor.y)),
            shape: CursorShape::Default,
            blinking: true,
        };
    }
    // `render_client_overlay` draws the overlay over the notices and
    // the restored mode bar.
    app.navigator_hits = if let Some(navigator) = app.navigator.as_ref() {
        overlay_painted = true;
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        crate::chrome::popup_frame::dim_backdrop(
            buf,
            &app.shell.palette,
            app.shell.popup_backdrop,
            None,
        );
        crate::chrome::navigator_render::render_navigator_overlay_with_shadow(
            buf,
            navigator,
            &app.projection.endpoints,
            &app.projection.active_endpoint_id,
            &app.shell.palette,
            app.shell.popup_shadow,
        )
        .unwrap_or_default()
    } else {
        crate::chrome::navigator_render::NavigatorRender::default()
    };
    cover_popup(occlusion, app.navigator_hits.area, buf.area, &app.shell);
    if let Some(cursor) = app.navigator_hits.cursor.as_ref() {
        app.want_cursor = CursorWish {
            pos: cursor.visible.then_some((cursor.x, cursor.y)),
            anchor: Some((cursor.x, cursor.y)),
            shape: CursorShape::Default,
            blinking: true,
        };
    }
    // The Settings overlay dims its background like help/dialogs.
    app.settings_hits = if let Some(settings) = app.settings.as_ref() {
        overlay_painted = true;
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        crate::chrome::popup_frame::dim_backdrop(
            buf,
            &app.shell.palette,
            app.shell.popup_backdrop,
            None,
        );
        crate::chrome::settings_render::render_settings_overlay_with_shadow(
            buf,
            settings,
            &app.shell.palette,
            app.shell.popup_shadow,
        )
        .unwrap_or_default()
    } else {
        crate::chrome::settings_render::SettingsRender::default()
    };
    cover_popup(occlusion, app.settings_hits.popup, buf.area, &app.shell);
    // The worktree overlays dim their background like the other modals.
    app.worktree_hits = if let Some(worktree) = app.worktree.as_ref() {
        overlay_painted = true;
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        crate::chrome::popup_frame::dim_backdrop(
            buf,
            &app.shell.palette,
            app.shell.popup_backdrop,
            None,
        );
        crate::chrome::worktree_render::render_worktree_overlay_with_shadow(
            buf,
            worktree,
            &app.shell.palette,
            app.shell.popup_shadow,
        )
        .unwrap_or_default()
    } else {
        crate::chrome::worktree_render::WorktreeRender::default()
    };
    cover_popup(occlusion, app.worktree_hits.area, buf.area, &app.shell);
    if let Some(cursor) = app.worktree_hits.cursor.as_ref() {
        app.want_cursor = CursorWish {
            pos: cursor.visible.then_some((cursor.x, cursor.y)),
            anchor: Some((cursor.x, cursor.y)),
            shape: CursorShape::Default,
            blinking: true,
        };
    }
    // The update card dims the background like the other overlays.
    if let Some(modal) = app.update_modal.as_ref() {
        overlay_painted = true;
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        crate::chrome::popup_frame::dim_backdrop(
            buf,
            &app.shell.palette,
            app.shell.popup_backdrop,
            None,
        );
        let view = crate::app::update_modal::view(
            modal,
            &app.update_state,
            app.update_latest.as_deref(),
            app.update_notes_fetching,
            app.install.as_ref(),
        );
        let rendered = crate::chrome::update_modal::render_with_shadow(
            buf,
            &view,
            &app.shell.palette,
            app.shell.popup_shadow,
        );
        if let (Some(modal), Some(rendered)) = (app.update_modal.as_mut(), rendered) {
            modal.render = rendered;
        }
        if let Some(area) = app.update_modal.as_ref().map(|modal| modal.render.area) {
            cover_popup(occlusion, area, buf.area, &app.shell);
        }
    }
    // Quick Preview modal for clicked file links (hc-tui only).
    if app.render_file_preview(buf) {
        overlay_painted = true;
        cover_popup_start(occlusion, app.file_preview_hits.area, buf.area, &app.shell);
        let rect = crate::app::notices::render(app, buf, area, card_offset);
        occlusion.cover(rect);
    }
    // The machines popup dims everything painted so far, so a notice
    // raised while it is open is drawn again above it.
    let machines_area = app.render_machines(buf);
    if !machines_area.is_empty() {
        overlay_painted = true;
        cover_popup(occlusion, machines_area, buf.area, &app.shell);
        let rect = crate::app::notices::render(app, buf, area, card_offset);
        occlusion.cover(rect);
    }
    overlay_painted |= app.dialog.is_some();
    app.render_dialog(buf);
    cover_popup(occlusion, app.dialog_hits.area, buf.area, &app.shell);
    // The global command menu hangs above the sidebar footer's `menu`
    // launcher; the reference suppresses the host cursor while it is open.
    let global_menu = app.global_menu.as_ref().map(|menu| menu.highlighted);
    if let Some(highlighted) = global_menu {
        overlay_painted = true;
        // Same wire-frame rebuild as the other overlays: extended
        // underline bits drop before the menu paints.
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        let items = app.global_menu_items();
        let launcher = app.hit_map.global_launcher;
        if let Some(rendered) = crate::chrome::global_menu::render(
            buf,
            launcher,
            highlighted,
            &items,
            &app.shell.palette,
            app.shell.popup_shadow,
        ) {
            app.hit_map.global_menu_rows = rendered.rows;
            cover_popup(occlusion, rendered.area, buf.area, &app.shell);
        }
        app.want_cursor.pos = None;
        app.want_cursor.anchor = None;
    } else {
        app.hit_map.global_menu_rows.clear();
    }
    // The context menu is the topmost shell overlay; the reference
    // suppresses the host cursor while it is open.
    if let Some(menu) = &app.menu {
        overlay_painted = true;
        // The source composes overlays by rebuilding the wire frame as
        // ratatui cells (wire.rs u16_to_modifier drops extended underline
        // bits); it does not dim the background for the context menu.
        for cell in &mut buf.content {
            cell.modifier = Modifier::from_bits_truncate(cell.modifier.bits() & !0xf000);
        }
        if let Some(rendered) = crate::chrome::menu::render_context_menu_with_shadow(
            buf,
            menu,
            &app.shell.palette,
            app.shell.popup_shadow,
        ) {
            app.hit_map.context_menu_rows = rendered.rows;
            cover_popup(occlusion, rendered.area, buf.area, &app.shell);
        }
        app.want_cursor.pos = None;
        app.want_cursor.anchor = None;
    } else {
        app.hit_map.context_menu_rows.clear();
    }
    // Derived from herdr protocol/render_ansi.rs::frame_with_drawn_cursor.
    if app.shell.draw_host_cursor
        && let Some(position) = app.want_cursor.pos.take()
    {
        app.last_visible_cursor = Some(position);
        buf[position].modifier ^= Modifier::REVERSED;
        app.want_cursor.anchor = Some(position);
    }
    (mode_bar, overlay_painted)
}
