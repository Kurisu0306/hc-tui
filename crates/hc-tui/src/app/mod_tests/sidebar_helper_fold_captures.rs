//! `TestBackend` visual verification captures for Phase 1 sidebar fold modes
//! (`(a)` both flags off, `(b)` `fold_worker_helpers`, `(c)` `fold_idle_agents`).
use super::super::agent_fixtures::has_header;
use super::*;

fn capture_sidebar_lines(app: &mut App) -> Vec<String> {
    let backend = draw_to(app, 100, 30);
    screen_lines(&backend)
        .into_iter()
        .map(|line| {
            line.chars()
                .take(26)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .filter(|line| !line.is_empty())
        .collect()
}

#[tokio::test]
async fn capture_sidebar_rendering_for_flag_combinations() {
    let terms = vec![
        tabbed("t1", "lead", "shop", "working", 0),
        worker_with("t2", "helper-done", "t1", "done", 1),
        worker_with("t3", "helper-wait", "t1", "waiting", 2),
        worker_with("t4", "helper-blk", "t1", "blocked", 3),
        tabbed("t5", "sleeper", "quiet", "idle", 4),
    ];

    // (a) Both flags false -> identical to legacy output (no fold summaries, toggles, or idle header).
    let prefs_a = temp_prefs_file("cap-a");
    let mut a_app = build_fold_app(false, false, prefs_a.clone(), terms.clone(), vec![]);
    a_app.focused = Some("t1".into());
    a_app.refresh_projection();
    let lines_a = capture_sidebar_lines(&mut a_app);
    println!("=== CAPTURE (a) flags false ===\n{}\n", lines_a.join("\n"));
    let joined_a = lines_a.join("\n");
    assert!(joined_a.contains("helper-done") && joined_a.contains("sleeper"));
    assert!(!joined_a.contains("helpers") && !joined_a.contains("idle 1"));

    // (b) fold_worker_helpers = true: folded (Blocked peek-through + `+2 helpers`) then expanded (`▾`).
    let prefs_b = temp_prefs_file("cap-b");
    let mut b_app = build_fold_app(true, false, prefs_b.clone(), terms.clone(), vec![]);
    b_app.focused = Some("t1".into());
    b_app.refresh_projection();
    let lines_b_folded = capture_sidebar_lines(&mut b_app);
    println!(
        "=== CAPTURE (b1) helpers folded ===\n{}\n",
        lines_b_folded.join("\n")
    );
    let joined_b1 = lines_b_folded.join("\n");
    assert!(joined_b1.contains("helper-blk"));
    assert!(joined_b1.contains("+2 helpers"));
    assert!(!joined_b1.contains("helper-done"));

    let sum_rect = b_app.hit_map.extra.agent_helper_summaries[0].0;
    press(&mut b_app, sum_rect);
    let lines_b_open = capture_sidebar_lines(&mut b_app);
    println!(
        "=== CAPTURE (b2) helpers expanded ===\n{}\n",
        lines_b_open.join("\n")
    );
    let joined_b2 = lines_b_open.join("\n");
    assert!(joined_b2.contains("helper-done") && joined_b2.contains("helper-wait"));
    assert!(joined_b2.contains("▾"));

    // (c) fold_idle_agents = true: collapsed (`▸ idle 1`) then expanded (`▾ idle 1`).
    let prefs_c = temp_prefs_file("cap-c");
    let mut c_app = build_fold_app(false, true, prefs_c.clone(), terms, vec![]);
    c_app.focused = Some("t1".into());
    c_app.refresh_projection();
    let lines_c_folded = capture_sidebar_lines(&mut c_app);
    println!(
        "=== CAPTURE (c1) idle collapsed ===\n{}\n",
        lines_c_folded.join("\n")
    );
    let joined_c1 = lines_c_folded.join("\n");
    assert!(has_header(&joined_c1, "idle", "1 ▸") && !joined_c1.contains("sleeper"));

    let idle_rect = c_app.hit_map.extra.agent_idle_header.unwrap();
    press(&mut c_app, idle_rect);
    let lines_c_open = capture_sidebar_lines(&mut c_app);
    println!(
        "=== CAPTURE (c2) idle expanded ===\n{}\n",
        lines_c_open.join("\n")
    );
    let joined_c2 = lines_c_open.join("\n");
    assert!(has_header(&joined_c2, "idle", "▾") && joined_c2.contains("sleeper"));
    let _ = std::fs::remove_dir_all(prefs_a.parent().unwrap());
    let _ = std::fs::remove_dir_all(prefs_b.parent().unwrap());
    let _ = std::fs::remove_dir_all(prefs_c.parent().unwrap());
}
