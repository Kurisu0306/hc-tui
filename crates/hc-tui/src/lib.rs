//! `hc-tui`: a terminal client with shared layout for `herdr-core` (`hc`).
//!
//! The binary parses `--session`/`--remote`, resolves the endpoint and
//! runs the current-thread application: a reconnecting watcher feeds
//! the sidebar and shared layout, persistent VTs paint every visible pane
//! through `hc-vt`, and configured bindings drive navigation. Input,
//! geometry and lifecycle code is separated from I/O for tests.

pub mod app;
pub mod build_info;
pub mod chrome;
pub mod cli;
mod cli_endpoint;
mod clipboard;
mod clipdrop;
pub mod config;
pub(crate) mod copy_buffer;
pub mod copy_mode;
pub(crate) mod copy_window;
pub mod core_start;
pub mod diag;
pub(crate) mod file_links;
pub(crate) mod hibernate;
pub mod host;
pub mod host_out;
pub(crate) mod hyperlinks;
pub mod import_cli;
pub mod import_v1;
pub mod input;
mod kitty_graphics;
pub mod preferences;
pub mod project;
pub mod restart;

pub(crate) mod install_source;
pub mod raw_events;
pub mod raw_frames;
pub mod raw_input;
#[cfg(unix)]
pub mod reader;
pub mod selection;
pub mod sidebar;
pub mod term;
pub mod terminal_modes;
pub mod terminal_notify;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod test_workers;
#[cfg(test)]
mod testcore;
pub mod update_check;
pub(crate) mod update_install;
pub(crate) mod update_markdown;
pub(crate) mod update_notes;
pub(crate) mod update_run;
pub mod update_state;
pub(crate) mod waiting;
mod word_select;
pub(crate) mod workspace_branch;
pub mod worktree;
pub(crate) mod worktree_submodules;

mod mouse_geometry;

mod ansi;

mod keybind_help;

pub mod layout;

pub mod nesting;

pub mod operations;
pub mod popup_size;
pub mod structure;

#[cfg(test)]
mod project_opaque_space_tests;
