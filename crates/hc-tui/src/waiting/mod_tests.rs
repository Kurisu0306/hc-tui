//! Eligibility, probe plans, the layer-2 table and the overlay rule.
use super::*;
use crate::chrome::status::AgentStatus;
use hc_proto::terminal::{Foreground, Status};

fn agent(address: &str, word: &str, app: &str) -> hc_proto::terminal::Terminal {
    let mut term = crate::sidebar::fixture::agent(address, word);
    term.status = Some(Status {
        state: word.into(),
        app: app.into(),
        ..Status::default()
    });
    term.foreground = Some(Foreground {
        pid: 4242,
        name: app.into(),
        argv: vec![app.into()],
        cwd: "/home/user/proj".into(),
    });
    term
}

/// A verdict probed for `term`'s current fingerprint.
fn verdict_for(term: &hc_proto::terminal::Terminal, waiting: bool) -> Verdict {
    Verdict {
        fingerprint: Fingerprint::of(term).unwrap(),
        waiting,
        candidate: false,
        probed_at: Instant::now(),
        reprobe: false,
    }
}

#[test]
fn the_overlay_replaces_a_shown_idle() {
    let idle = verdict_for(&agent("t1", "idle", "devin"), true);
    assert_eq!(
        overlay(AgentStatus::Idle, Some(&idle)),
        AgentStatus::Waiting
    );
    assert_eq!(overlay(AgentStatus::Idle, None), AgentStatus::Idle);
    let quiet = verdict_for(&agent("t1", "idle", "devin"), false);
    assert_eq!(overlay(AgentStatus::Idle, Some(&quiet)), AgentStatus::Idle);
    // An unseen completion keeps `Done` — Waiting never hides it.
    assert_eq!(overlay(AgentStatus::Done, Some(&idle)), AgentStatus::Done);
    // Blocked and unknown pass through untouched, and a verdict probed
    // for an idle word never covers a shown Working.
    for status in [
        AgentStatus::Working,
        AgentStatus::Blocked,
        AgentStatus::Unknown,
    ] {
        assert_eq!(overlay(status, Some(&idle)), status);
    }
}

#[test]
fn a_working_word_verdict_covers_a_shown_working_only() {
    let working = verdict_for(&agent("t1", "working", "claude-code"), true);
    assert_eq!(
        overlay(AgentStatus::Working, Some(&working)),
        AgentStatus::Waiting
    );
    let busy = verdict_for(&agent("t1", "working", "claude-code"), false);
    assert_eq!(
        overlay(AgentStatus::Working, Some(&busy)),
        AgentStatus::Working
    );
    // Blocked always wins; Done keeps its completion.
    for status in [AgentStatus::Blocked, AgentStatus::Done] {
        assert_eq!(overlay(status, Some(&working)), status);
    }
}

#[test]
fn only_claude_code_has_a_layer2_entry_today() {
    use super::Layer2;
    // Claude reports `working` while background tasks outlive its turn:
    // its sessions file covers that word as well as the idle ones.
    for word in ["idle", "done", "working"] {
        assert_eq!(
            layer2_for("claude-code", word),
            Some(Layer2::ClaudeSessions),
            "{word}"
        );
    }
    for word in ["blocked", "error", "mystery"] {
        assert_eq!(layer2_for("claude-code", word), None, "{word}");
    }
    for app in ["devin", "codex", "cursor-agent", "agy", "opencode", ""] {
        assert_eq!(layer2_for(app, "idle"), None, "{app}");
        assert_eq!(layer2_for(app, "working"), None, "{app}");
    }
}

#[test]
fn eligibility_needs_a_live_reporter_and_a_foreground_pid() {
    // A plain live agent with a foreground pid is probeable.
    assert!(Fingerprint::of(&agent("t1", "idle", "devin")).is_some());
    // No foreground — nothing to walk descendants of.
    let mut term = agent("t1", "idle", "devin");
    term.foreground = None;
    assert_eq!(Fingerprint::of(&term), None);
    // Finished and lost terminals are never eligible.
    let mut term = agent("t1", "idle", "devin");
    term.state = "finished".into();
    assert_eq!(Fingerprint::of(&term), None);
    // No agent record at all — nothing to overlay.
    let mut term = agent("t1", "idle", "devin");
    term.status = None;
    assert_eq!(Fingerprint::of(&term), None);
    // Blocked, error and unknown words are never probed.
    assert_eq!(Fingerprint::of(&agent("t1", "blocked", "devin")), None);
    assert_eq!(Fingerprint::of(&agent("t1", "error", "devin")), None);
    assert_eq!(Fingerprint::of(&agent("t1", "mystery", "devin")), None);
}

#[test]
fn the_fingerprint_pins_state_pid_incarnation_and_record() {
    let term = agent("t1", "idle", "devin");
    let fingerprint = Fingerprint::of(&term).unwrap();
    assert_eq!(fingerprint.pid, 4242);
    assert_eq!(fingerprint.created_ms, term.created_ms);
    assert_eq!(fingerprint.record, None);
    assert_eq!(fingerprint.word, "idle");

    for mutate in [
        (|t: &mut hc_proto::terminal::Terminal| {
            t.status.as_mut().unwrap().state = "done".into();
        }) as fn(&mut hc_proto::terminal::Terminal),
        |t| t.foreground.as_mut().unwrap().pid = 7,
        |t| t.created_ms += 1,
    ] {
        let mut changed = term.clone();
        mutate(&mut changed);
        assert_ne!(Fingerprint::of(&changed), Some(fingerprint.clone()));
    }
    // A different winning record is a different fingerprint.
    let mut changed = term.clone();
    changed.status = None;
    changed.records.insert(
        "sub".into(),
        Status {
            state: "idle".into(),
            app: "devin".into(),
            ..Status::default()
        },
    );
    let named = Fingerprint::of(&changed).unwrap();
    assert_eq!(named.record.as_deref(), Some("sub"));
    assert_ne!(named, fingerprint);
}

#[test]
fn a_probe_plan_routes_each_layer_to_the_terminals_machine() {
    // Local terminal, generic agent: process tree only.
    let plan = probe_plan(&agent("t7", "idle", "devin")).unwrap();
    assert_eq!(plan.machine, None);
    assert!(plan.process_tree);
    assert_eq!(plan.layer2, None);
    // A remote terminal routes to its machine.
    let plan = probe_plan(&agent("host-b/t7", "idle", "devin")).unwrap();
    assert_eq!(plan.machine.as_deref(), Some("host-b"));
    // Claude on an idle word gets the sessions file too.
    let plan = probe_plan(&agent("t7", "done", "claude-code")).unwrap();
    assert!(plan.process_tree);
    assert_eq!(plan.layer2, Some(Layer2::ClaudeSessions));
    // Claude on a working word reads only the sessions file — no
    // process listing runs for it.
    let plan = probe_plan(&agent("t7", "working", "claude-code")).unwrap();
    assert!(!plan.process_tree);
    assert_eq!(plan.layer2, Some(Layer2::ClaudeSessions));
    // A working word without an entry probes nothing.
    assert_eq!(probe_plan(&agent("t7", "working", "devin")), None);
    // Blocked is never probed.
    assert_eq!(probe_plan(&agent("t7", "blocked", "claude-code")), None);
}

fn with_msg(mut term: hc_proto::terminal::Terminal, msg: &str) -> hc_proto::terminal::Terminal {
    term.status.as_mut().unwrap().msg = msg.into();
    term
}

#[test]
fn a_working_word_pins_the_roots_message_as_its_turn_key() {
    let shells = with_msg(
        agent("t1", "working", "claude-code"),
        "2 shells still running",
    );
    let fingerprint = Fingerprint::of(&shells).unwrap();
    assert_eq!(
        fingerprint.turn_key,
        Some(("working".into(), "2 shells still running".into()))
    );
    // A new turn keeps `working` but moves the message to the task
    // title: the fingerprint changes, so a Waiting verdict drops.
    let turn = with_msg(shells.clone(), "Review the parser");
    assert_ne!(Fingerprint::of(&turn), Some(fingerprint.clone()));
    // A done root with a working background record: the record wins,
    // and the root starting a new turn takes the win back.
    let mut background = with_msg(agent("t1", "done", "claude-code"), "");
    background.records.insert(
        "task-1".into(),
        Status {
            state: "working".into(),
            app: "claude-code".into(),
            title: "Watch the build".into(),
            ..Status::default()
        },
    );
    let waiting = Fingerprint::of(&background).unwrap();
    assert_eq!(waiting.record.as_deref(), Some("task-1"));
    assert_eq!(waiting.turn_key, Some(("done".into(), String::new())));
    let mut started = background.clone();
    started.status.as_mut().unwrap().state = "working".into();
    let busy = Fingerprint::of(&started).unwrap();
    assert_eq!(busy.record, None);
    assert_ne!(busy, waiting);
}

#[test]
fn an_idle_word_ignores_message_churn() {
    // The process layer's two-listing count survives a moved message.
    let idle = Fingerprint::of(&with_msg(agent("t1", "idle", "devin"), "a")).unwrap();
    assert_eq!(idle.turn_key, None);
    let moved = Fingerprint::of(&with_msg(agent("t1", "idle", "devin"), "b"));
    assert_eq!(moved, Some(idle));
}

#[test]
fn only_a_moved_working_message_keeps_the_same_run() {
    let two = with_msg(
        agent("t1", "working", "claude-code"),
        "2 shells still running",
    );
    let before = Fingerprint::of(&two).unwrap();
    let one = Fingerprint::of(&with_msg(two.clone(), "1 shell still running")).unwrap();
    assert!(one.message_moved(&before));
    // Identical is not a move; a new pid, incarnation or word is a new run.
    assert!(!before.message_moved(&before));
    let mut other = with_msg(two.clone(), "1 shell still running");
    other.foreground.as_mut().unwrap().pid = 7;
    assert!(!Fingerprint::of(&other).unwrap().message_moved(&before));
    let mut rerun = with_msg(two.clone(), "1 shell still running");
    rerun.created_ms += 1;
    assert!(!Fingerprint::of(&rerun).unwrap().message_moved(&before));
    let idle = Fingerprint::of(&with_msg(agent("t1", "idle", "claude-code"), "x")).unwrap();
    assert!(!idle.message_moved(&before));
    // A done root starting a turn changes the winning record: a new run.
    let mut background = with_msg(agent("t1", "done", "claude-code"), "");
    background.records.insert(
        "task-1".into(),
        Status {
            state: "working".into(),
            ..Status::default()
        },
    );
    let waiting = Fingerprint::of(&background).unwrap();
    let mut started = background.clone();
    started.status.as_mut().unwrap().state = "working".into();
    assert!(!Fingerprint::of(&started).unwrap().message_moved(&waiting));
    // Its root changing message alone, record still winning, is a move.
    let moved = Fingerprint::of(&with_msg(background, "1 shell still running")).unwrap();
    assert!(moved.message_moved(&waiting));
}
