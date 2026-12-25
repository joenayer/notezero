//! Unit tests for NoteZero's Fluent 2 loading progress state machine.

use notezero::core::load_progress::{
    blend_colorref, ease_out_cubic, evict_closed_tab_budget, retain_closed_tab_snapshot,
    LoadBarPhase, LoadBarState, FINISH_DURATION_MS, MAX_CLOSED_TABS_TOTAL_BYTES,
    MAX_CLOSED_TAB_TEXT_BYTES, SHOW_DELAY_MS, SWEEP_PERIOD_MS,
};

#[test]
fn fast_file_open_under_delay_never_flashes_bar() {
    let mut bar = LoadBarState::new();
    bar.begin_load(1_000);
    let mid = bar.tick(1_000 + SHOW_DELAY_MS - 5, false);
    assert!(!mid.visible, "bar must stay hidden under SHOW_DELAY_MS");
    assert!(mid.active, "timer remains armed while waiting delay");

    bar.complete(1_000 + SHOW_DELAY_MS - 1);
    assert_eq!(bar.phase(), LoadBarPhase::Idle);
    let done = bar.tick(1_000 + SHOW_DELAY_MS + 10, false);
    assert!(!done.visible);
    assert!(!done.active);
}

#[test]
fn slow_file_open_sweeps_then_finishes_with_ease_out() {
    let mut bar = LoadBarState::new();
    bar.begin_load(100);
    let f0 = bar.tick(100 + SHOW_DELAY_MS, false);
    assert!(f0.visible);
    assert!(f0.active);

    let f_mid = bar.tick(100 + SHOW_DELAY_MS + SWEEP_PERIOD_MS / 2, false);
    assert!(f_mid.visible);
    assert!(f_mid.end_frac > f_mid.start_frac);
    assert!(f_mid.end_frac <= 1.0);

    let finish_start = 100 + SHOW_DELAY_MS + SWEEP_PERIOD_MS;
    bar.complete(finish_start);
    let f_fin = bar.tick(finish_start + FINISH_DURATION_MS / 2, false);
    assert!(f_fin.visible);
    assert!(
        f_fin.end_frac > 0.9,
        "ease-out should reach near 100% quickly"
    );
    assert!(f_fin.opacity > 0.0 && f_fin.opacity < 1.0);

    let f_end = bar.tick(finish_start + FINISH_DURATION_MS, false);
    assert!(!f_end.visible);
    assert!(!f_end.active);
    assert_eq!(bar.phase(), LoadBarPhase::Idle);
}

#[test]
fn determinate_hydration_and_retarget_interruption() {
    let mut bar = LoadBarState::new();
    bar.set_hydration(256, 1024, 500);
    let f1 = bar.tick(516, false);
    assert!(f1.visible);
    assert!((f1.end_frac - 0.25).abs() < 0.01);

    // Opening another file mid-hydration retargets smoothly to indeterminate without flashing off.
    bar.begin_load(532);
    assert!(matches!(bar.phase(), LoadBarPhase::Indeterminate { .. }));
    let f2 = bar.tick(600, false);
    assert!(f2.visible);
}

#[test]
fn reduced_motion_uses_steady_non_sweeping_indicator() {
    let mut bar = LoadBarState::new();
    bar.begin_load(0);
    let f1 = bar.tick(SHOW_DELAY_MS + 100, true);
    let f2 = bar.tick(SHOW_DELAY_MS + 400, true);
    assert!(f1.visible && f1.reduced_motion);
    assert_eq!(f1.start_frac, 0.0);
    assert_eq!(f1.end_frac, 1.0);
    assert_eq!(f1, f2, "reduced motion must not sweep horizontally");
    assert!(ease_out_cubic(0.5) > 0.8);
}

#[test]
fn colorref_blend_interpolates_smoothly_without_snaps() {
    const {
        assert!(
            SHOW_DELAY_MS >= 100,
            "frequency gate must suppress sub-100ms flashes"
        );
    }
    let bg = 0x0020_2020u32;
    let fg = 0x00E0_8040u32;
    assert_eq!(blend_colorref(bg, fg, 0.0), bg);
    assert_eq!(blend_colorref(bg, fg, 1.0), fg);
    let mid = blend_colorref(bg, fg, 0.5);
    assert_eq!(mid & 0xFF, 0x30);
    assert_eq!((mid >> 8) & 0xFF, 0x50);
    assert_eq!((mid >> 16) & 0xFF, 0x80);
}

#[test]
fn determinate_hydration_does_not_spin_animation_timer() {
    let mut bar = LoadBarState::new();
    bar.set_hydration(512, 4096, 100);
    assert!(matches!(bar.phase(), LoadBarPhase::Determinate { .. }));
    assert!(
        bar.is_active(),
        "bar remains active/visible during hydration"
    );
    assert!(
        !bar.needs_timer(),
        "determinate hydration must not keep a 60fps animation timer spinning"
    );
    let f = bar.tick(116, false);
    assert!(f.visible);
    assert!(!f.active);

    // Completing hydration transitions to Finishing, which briefly animates and disarms.
    bar.complete(200);
    assert!(bar.needs_timer());
    let done = bar.tick(200 + FINISH_DURATION_MS, false);
    assert!(!done.visible && !done.active);
    assert!(!bar.is_active() && !bar.needs_timer());
}

#[test]
fn closed_tab_retention_pins_zero_bytes_for_clean_files_and_caps_dirty_budget() {
    // Exact boundary (4 MiB) is retained for dirty tabs; +1 byte degrades/skips.
    let exact_cap = "a".repeat(MAX_CLOSED_TAB_TEXT_BYTES);
    assert_eq!(
        retain_closed_tab_snapshot(true, true, &exact_cap).map(|(t, d)| (t.len(), d)),
        Some((MAX_CLOSED_TAB_TEXT_BYTES, true))
    );
    // Clean on-disk file (even huge 200+ MB JSON): pins 0 bytes in RAM.
    let huge_sample = "x".repeat(MAX_CLOSED_TAB_TEXT_BYTES + 1);
    assert_eq!(
        retain_closed_tab_snapshot(true, false, &huge_sample),
        Some((String::new(), false))
    );
    // Dirty on-disk file over single-tab cap degrades to clean path-only entry.
    assert_eq!(
        retain_closed_tab_snapshot(true, true, &huge_sample),
        Some((String::new(), false))
    );
    // Oversized untitled scratch buffer is skipped rather than pinning RAM.
    assert_eq!(retain_closed_tab_snapshot(false, true, &huge_sample), None);
    // Small dirty/untitled tab is retained verbatim.
    assert_eq!(
        retain_closed_tab_snapshot(false, true, "draft note"),
        Some(("draft note".to_owned(), true))
    );

    // Aggregate byte budget evicts oldest entries first while preserving newest.
    let mut stack = vec![
        vec![1u8; 6 * 1024 * 1024],
        vec![2u8; 6 * 1024 * 1024],
        vec![3u8; 6 * 1024 * 1024],
    ];
    evict_closed_tab_budget(&mut stack, 16, MAX_CLOSED_TABS_TOTAL_BYTES, Vec::len);
    assert_eq!(stack.len(), 2);
    assert_eq!(stack[0][0], 2);
    assert_eq!(stack[1][0], 3);
    assert!(stack.iter().map(Vec::len).sum::<usize>() <= MAX_CLOSED_TABS_TOTAL_BYTES);
}
