//! Pure-Rust Fluent 2 loading progress state machine.
//!
//! Applies Emil Kowalski's motion gates:
//! - Frequency gate: loads finishing under `SHOW_DELAY_MS` (120 ms) never flash a progress bar.
//! - Perceived speed: fast linear indeterminate sweep (`SWEEP_PERIOD_MS = 850 ms`) transitions
//!   smoothly into determinate hydration progress and a crisp `ease-out` finish (`200 ms`).
//! - Interruption: re-triggering a load retargets in place instead of snapping to zero.
//! - Reduced motion: disables horizontal sweep motion and renders a calm steady indicator.

/// Delay before showing the loading bar so instant small-file opens never flash.
pub const SHOW_DELAY_MS: u64 = 120;
/// Fast linear sweep cycle (ms) for indeterminate disk/parse loading.
pub const SWEEP_PERIOD_MS: u64 = 850;
/// Crisp `ease-out` completion sweep + fade duration (ms).
pub const FINISH_DURATION_MS: u64 = 200;
/// Width of the indeterminate highlight pill as a fraction of the viewport width.
const INDETERMINATE_SPAN: f32 = 0.28;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoadBarPhase {
    Idle,
    /// Load started; waiting `SHOW_DELAY_MS` before becoming visible.
    PendingDelay {
        started_ms: u64,
    },
    /// Active indeterminate sweep (disk I/O + decode/parse off the UI thread).
    Indeterminate {
        started_ms: u64,
    },
    /// Active determinate progress (e.g., streaming large-file hydration chunks).
    Determinate {
        started_ms: u64,
        fraction: f32,
    },
    /// Completing smoothly to 100% with `ease-out` fade.
    Finishing {
        started_ms: u64,
        from_fraction: f32,
    },
}

/// Pure geometry snapshot for one animation frame (0.0..=1.0 along the bar width).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoadBarFrame {
    pub visible: bool,
    pub active: bool,
    pub start_frac: f32,
    pub end_frac: f32,
    pub opacity: f32,
    pub reduced_motion: bool,
}

impl LoadBarFrame {
    pub const HIDDEN: Self = Self {
        visible: false,
        active: false,
        start_frac: 0.0,
        end_frac: 0.0,
        opacity: 0.0,
        reduced_motion: false,
    };
}

/// Stateful, interruptible loading progress controller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoadBarState {
    phase: LoadBarPhase,
}

impl Default for LoadBarState {
    fn default() -> Self {
        Self {
            phase: LoadBarPhase::Idle,
        }
    }
}

impl LoadBarState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn phase(&self) -> LoadBarPhase {
        self.phase
    }

    /// Returns `true` when the loading bar is not idle.
    pub fn is_active(&self) -> bool {
        !matches!(self.phase, LoadBarPhase::Idle)
    }

    /// Returns `true` when the 60 fps animation timer should remain armed.
    ///
    /// `Determinate` renders a fixed fraction between hydration steps and repaints
    /// on demand without spinning a continuous 16 ms timer.
    pub fn needs_timer(&self) -> bool {
        matches!(
            self.phase,
            LoadBarPhase::PendingDelay { .. }
                | LoadBarPhase::Indeterminate { .. }
                | LoadBarPhase::Finishing { .. }
        )
    }

    /// Starts (or smoothly retargets) a file-open load cycle.
    pub fn begin_load(&mut self, now_ms: u64) {
        match self.phase {
            // If already visible, keep it visible without flashing back to zero.
            LoadBarPhase::Indeterminate { .. } => {}
            LoadBarPhase::Determinate { .. } | LoadBarPhase::Finishing { .. } => {
                self.phase = LoadBarPhase::Indeterminate { started_ms: now_ms };
            }
            LoadBarPhase::Idle | LoadBarPhase::PendingDelay { .. } => {
                self.phase = LoadBarPhase::PendingDelay { started_ms: now_ms };
            }
        }
    }

    /// Reports determinate progress (e.g., progressive large-file `EDIT` hydration).
    pub fn set_hydration(&mut self, hydrated: usize, total: usize, now_ms: u64) {
        if total == 0 || hydrated >= total {
            self.complete(now_ms);
            return;
        }
        let frac = (hydrated as f32 / total as f32).clamp(0.05, 0.99);
        match self.phase {
            LoadBarPhase::Idle => {
                // Large-file hydration always spans multiple frames; show after short delay
                // or immediately if already past threshold.
                self.phase = LoadBarPhase::Determinate {
                    started_ms: now_ms,
                    fraction: frac,
                };
            }
            LoadBarPhase::PendingDelay { started_ms } => {
                if now_ms.saturating_sub(started_ms) >= SHOW_DELAY_MS {
                    self.phase = LoadBarPhase::Determinate {
                        started_ms,
                        fraction: frac,
                    };
                }
            }
            LoadBarPhase::Indeterminate { started_ms }
            | LoadBarPhase::Determinate { started_ms, .. }
            | LoadBarPhase::Finishing { started_ms, .. } => {
                self.phase = LoadBarPhase::Determinate {
                    started_ms,
                    fraction: frac,
                };
            }
        }
    }

    /// Marks the active load as finished.
    ///
    /// If the load completed inside `SHOW_DELAY_MS`, transitions straight to `Idle`
    /// with zero visual flash. Otherwise runs a crisp `160 ms` `ease-out` finish.
    pub fn complete(&mut self, now_ms: u64) {
        match self.phase {
            LoadBarPhase::Idle | LoadBarPhase::PendingDelay { .. } => {
                self.phase = LoadBarPhase::Idle;
            }
            LoadBarPhase::Indeterminate { .. } => {
                self.phase = LoadBarPhase::Finishing {
                    started_ms: now_ms,
                    from_fraction: 0.72,
                };
            }
            LoadBarPhase::Determinate { fraction, .. } => {
                self.phase = LoadBarPhase::Finishing {
                    started_ms: now_ms,
                    from_fraction: fraction.clamp(0.0, 1.0),
                };
            }
            LoadBarPhase::Finishing { .. } => {}
        }
    }

    /// Immediately cancels any active animation (e.g., error or window close).
    pub fn cancel(&mut self) {
        self.phase = LoadBarPhase::Idle;
    }

    /// Advances the state machine to `now_ms` and computes the exact bar geometry.
    pub fn tick(&mut self, now_ms: u64, reduced_motion: bool) -> LoadBarFrame {
        match self.phase {
            LoadBarPhase::Idle => LoadBarFrame::HIDDEN,
            LoadBarPhase::PendingDelay { started_ms } => {
                if now_ms.saturating_sub(started_ms) < SHOW_DELAY_MS {
                    return LoadBarFrame {
                        visible: false,
                        active: true,
                        start_frac: 0.0,
                        end_frac: 0.0,
                        opacity: 0.0,
                        reduced_motion,
                    };
                }
                self.phase = LoadBarPhase::Indeterminate { started_ms: now_ms };
                self.frame_indeterminate(now_ms, now_ms, reduced_motion)
            }
            LoadBarPhase::Indeterminate { started_ms } => {
                self.frame_indeterminate(started_ms, now_ms, reduced_motion)
            }
            LoadBarPhase::Determinate { fraction, .. } => LoadBarFrame {
                visible: true,
                active: false,
                start_frac: 0.0,
                end_frac: fraction.clamp(0.05, 1.0),
                opacity: 1.0,
                reduced_motion,
            },
            LoadBarPhase::Finishing {
                started_ms,
                from_fraction,
            } => {
                let elapsed = now_ms.saturating_sub(started_ms);
                if elapsed >= FINISH_DURATION_MS {
                    self.phase = LoadBarPhase::Idle;
                    return LoadBarFrame::HIDDEN;
                }
                let t = elapsed as f32 / FINISH_DURATION_MS as f32;
                let eased = ease_out_cubic(t);
                let end_frac = from_fraction + (1.0 - from_fraction) * eased;
                let opacity = (1.0 - t * t).clamp(0.0, 1.0);
                LoadBarFrame {
                    visible: true,
                    active: true,
                    start_frac: 0.0,
                    end_frac: end_frac.clamp(0.0, 1.0),
                    opacity,
                    reduced_motion,
                }
            }
        }
    }

    fn frame_indeterminate(
        &self,
        started_ms: u64,
        now_ms: u64,
        reduced_motion: bool,
    ) -> LoadBarFrame {
        if reduced_motion {
            return LoadBarFrame {
                visible: true,
                active: true,
                start_frac: 0.0,
                end_frac: 1.0,
                opacity: 0.65,
                reduced_motion: true,
            };
        }
        let elapsed = now_ms.saturating_sub(started_ms);
        let cycle = (elapsed % SWEEP_PERIOD_MS) as f32 / SWEEP_PERIOD_MS as f32;
        // Linear sweep from -span to 1.0, clamped to [0.0, 1.0] for crisp entry/exit.
        let head = cycle * (1.0 + INDETERMINATE_SPAN);
        let start_frac = (head - INDETERMINATE_SPAN).clamp(0.0, 1.0);
        let end_frac = head.clamp(0.0, 1.0);
        LoadBarFrame {
            visible: true,
            active: true,
            start_frac,
            end_frac,
            opacity: 1.0,
            reduced_motion: false,
        }
    }
}

/// Strong cubic ease-out (`1 - (1 - t)^3`) matching Emil Kowalski's crisp UI exit curve.
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    let inv = 1.0 - clamped;
    1.0 - inv * inv * inv
}

/// Linearly blends two Win32 `COLORREF` (`0x00BBGGRR`) values by `alpha` (`0.0 = bg`, `1.0 = fg`)
/// so GDI animations fade smoothly with zero mid-fade color snaps.
#[inline]
pub fn blend_colorref(bg: u32, fg: u32, alpha: f32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let r = (((bg & 0xFF) as f32) * inv + ((fg & 0xFF) as f32) * a)
        .round()
        .clamp(0.0, 255.0) as u32;
    let g = ((((bg >> 8) & 0xFF) as f32) * inv + (((fg >> 8) & 0xFF) as f32) * a)
        .round()
        .clamp(0.0, 255.0) as u32;
    let b = ((((bg >> 16) & 0xFF) as f32) * inv + (((fg >> 16) & 0xFF) as f32) * a)
        .round()
        .clamp(0.0, 255.0) as u32;
    r | (g << 8) | (b << 16)
}

/// Max single-tab in-memory text retained in `closed_tabs` (4 MiB).
pub const MAX_CLOSED_TAB_TEXT_BYTES: usize = 4 * 1024 * 1024;
/// Max aggregate in-memory text retained across all `closed_tabs` entries (16 MiB).
pub const MAX_CLOSED_TABS_TOTAL_BYTES: usize = 16 * 1024 * 1024;

/// Decides what `(text, dirty)` payload a closed-tab snapshot should retain in RAM.
///
/// Clean on-disk tabs retain **0 bytes** of text (`Ctrl+Shift+T` reloads from disk).
/// Dirty or untitled tabs exceeding `MAX_CLOSED_TAB_TEXT_BYTES` never pin hundreds of MiB
/// in RAM: on-disk tabs degrade to a clean path-only entry, and oversized untitled scratch
/// buffers are skipped (`None`).
pub fn retain_closed_tab_snapshot(
    has_path: bool,
    dirty: bool,
    text: &str,
) -> Option<(String, bool)> {
    if has_path && !dirty {
        return Some((String::new(), false));
    }
    if text.len() <= MAX_CLOSED_TAB_TEXT_BYTES {
        return Some((text.to_owned(), dirty));
    }
    if has_path {
        Some((String::new(), false))
    } else {
        None
    }
}

/// Evicts oldest closed-tab entries until both entry count and total retained text bytes
/// fit within budget.
pub fn evict_closed_tab_budget<T>(
    items: &mut Vec<T>,
    max_count: usize,
    max_total_bytes: usize,
    text_len: impl Fn(&T) -> usize,
) {
    while items.len() > max_count {
        items.remove(0);
    }
    let mut total: usize = items.iter().map(&text_len).sum();
    while total > max_total_bytes && !items.is_empty() {
        let removed = items.remove(0);
        total = total.saturating_sub(text_len(&removed));
    }
}
