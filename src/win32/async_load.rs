//! Off-UI-thread file loading and Fluent 2 2dp loading progress bar renderer.
//!
//! Keeps the Win32 message loop 100% responsive during disk I/O, encoding decode, and
//! Markdown/format parsing by running them on a background worker thread and posting
//! `WM_APP_FILE_LOADED` back to the main window.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    KillTimer, PostMessageW, SetTimer, SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, WM_APP,
};

use notezero::core::design_tokens::scale_dp;
use notezero::core::encoding::{compute_stats, is_dot_log, Encoding, LineEnding, TextStats};
use notezero::core::file_watch::FileStamp;
use notezero::core::load_progress::{blend_colorref, LoadBarFrame, LoadBarState};
use notezero::core::reader::{detect_format, extract_outline, DocFormat, Document, OutlineEntry};
use notezero::core::settings::ReaderMode;
use notezero::core::undo::UndoStack;

use crate::win32::dialogs::format_local_timestamp;
use crate::win32::large_file::{
    fast_decode_owned, initial_view_mode, is_large_file, parse_reader_document_with_options,
};
use crate::win32::theme::Palette;

/// Custom Win32 message posted by the background loader thread when a file finishes reading.
pub(crate) const WM_APP_FILE_LOADED: u32 = WM_APP + 42;
/// 60 fps (`16 ms`) animation timer for the Fluent 2 loading/hydration bar.
pub(crate) const TIMER_LOAD_ANIM: usize = 109;
const LOAD_ANIM_INTERVAL_MS: u32 = 16;

pub(crate) struct LoadedFileData {
    pub(crate) path: String,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) encoding: Encoding,
    pub(crate) line_ending: LineEnding,
    pub(crate) stats: TextStats,
    pub(crate) dirty: bool,
    pub(crate) format: DocFormat,
    pub(crate) target_mode: ReaderMode,
    pub(crate) doc: Option<Document>,
    pub(crate) outline: Vec<OutlineEntry>,
    pub(crate) undo: UndoStack,
    pub(crate) file_stamp: Option<FileStamp>,
    pub(crate) read_only: bool,
}

pub(crate) struct AsyncLoadResult {
    pub(crate) id: usize,
    pub(crate) path: String,
    pub(crate) outcome: Result<LoadedFileData, String>,
}

struct InFlightLoad {
    id: usize,
    title: String,
}

pub(crate) struct AsyncLoadManager {
    epoch: Instant,
    next_id: usize,
    in_flight: Vec<InFlightLoad>,
    ready: Arc<Mutex<Vec<AsyncLoadResult>>>,
    pub(crate) bar: LoadBarState,
    pub(crate) reduced_motion: bool,
}

impl AsyncLoadManager {
    pub(crate) fn new() -> Self {
        Self {
            epoch: Instant::now(),
            next_id: 1,
            in_flight: Vec::new(),
            ready: Arc::new(Mutex::new(Vec::new())),
            bar: LoadBarState::new(),
            reduced_motion: query_reduced_motion(),
        }
    }

    pub(crate) fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    pub(crate) fn refresh_reduced_motion(&mut self) {
        self.reduced_motion = query_reduced_motion();
    }

    pub(crate) fn is_loading(&self) -> bool {
        !self.in_flight.is_empty()
    }

    pub(crate) fn loading_label(&self) -> Option<String> {
        let first = self.in_flight.first()?;
        if self.in_flight.len() == 1 {
            Some(format!("Opening {}…", first.title))
        } else {
            Some(format!(
                "Opening {} (+{} more)…",
                first.title,
                self.in_flight.len() - 1
            ))
        }
    }

    /// Spawns a background worker to read, decode, and parse `path` off the UI thread.
    /// Supports concurrent multi-file opens (CLI, drag-and-drop, rapid Ctrl+O) without dropping requests.
    pub(crate) fn start_open(
        &mut self,
        hwnd: HWND,
        path: String,
        force_enc: Option<Encoding>,
        mask_secrets: bool,
    ) {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let title = Path::new(&path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&path)
            .to_owned();
        self.in_flight.push(InFlightLoad { id, title });

        let ready = Arc::clone(&self.ready);
        let now = self.now_ms();
        self.bar.begin_load(now);
        arm_timer(hwnd);

        let hwnd_raw = hwnd as usize;
        crate::win32::modal_util::spawn_bg(Box::new(move || {
            let outcome = load_file_worker(&path, force_enc, mask_secrets);
            if let Ok(mut q) = ready.lock() {
                q.push(AsyncLoadResult { id, path, outcome });
            }
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_APP_FILE_LOADED, id, 0);
            }
        }));
    }

    /// Consumes a completed background load by `msg_id` (draining the shared queue so
    /// concurrent multi-file opens never drop or reorder-stall).
    pub(crate) fn take_completed(&mut self, msg_id: usize) -> Option<AsyncLoadResult> {
        let res = {
            let mut q = self.ready.lock().ok()?;
            let fallback = (!q.is_empty()).then_some(0);
            let pos = q.iter().position(|r| r.id == msg_id).or(fallback)?;
            q.remove(pos)
        };
        self.in_flight.retain(|f| f.id != res.id);
        Some(res)
    }

    pub(crate) fn has_in_flight(&self) -> bool {
        !self.in_flight.is_empty()
    }

    pub(crate) fn notify_hydration(&mut self, hwnd: HWND, hydrated: usize, total: usize) {
        let now = self.now_ms();
        self.bar.set_hydration(hydrated, total, now);
        if self.bar.needs_timer() {
            arm_timer(hwnd);
        } else {
            disarm_timer(hwnd);
        }
    }

    pub(crate) fn complete_bar(&mut self, hwnd: HWND) {
        let now = self.now_ms();
        self.bar.complete(now);
        if self.bar.needs_timer() {
            arm_timer(hwnd);
        } else {
            disarm_timer(hwnd);
        }
    }

    pub(crate) fn retarget_in_flight(&mut self, hwnd: HWND) {
        let now = self.now_ms();
        self.bar.begin_load(now);
        if self.bar.needs_timer() {
            arm_timer(hwnd);
        }
    }

    pub(crate) fn cancel_bar(&mut self, hwnd: HWND) {
        self.bar.cancel();
        disarm_timer(hwnd);
    }

    pub(crate) fn tick_frame(&mut self, hwnd: HWND) -> LoadBarFrame {
        let now = self.now_ms();
        let frame = self.bar.tick(now, self.reduced_motion);
        if !frame.active {
            disarm_timer(hwnd);
        }
        frame
    }

    pub(crate) fn current_frame(&mut self) -> LoadBarFrame {
        let now = self.now_ms();
        self.bar.tick(now, self.reduced_motion)
    }
}

fn arm_timer(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe {
            SetTimer(hwnd, TIMER_LOAD_ANIM, LOAD_ANIM_INTERVAL_MS, None);
        }
    }
}

fn disarm_timer(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe {
            KillTimer(hwnd, TIMER_LOAD_ANIM);
        }
    }
}

fn query_reduced_motion() -> bool {
    let mut anim_enabled: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut anim_enabled as *mut i32).cast(),
            0,
        )
    };
    ok != 0 && anim_enabled == 0
}

/// Decodes raw file bytes for a GUI tab, intercepting binary OneNote (`.one`/`.onepkg`)
/// containers into read-only Markdown before text decoding.
pub(crate) fn decode_file_for_tab(
    path: &str,
    bytes: Vec<u8>,
    force_enc: Option<Encoding>,
) -> Result<(String, Encoding, LineEnding, TextStats, bool), String> {
    if let Some(res) = notezero::core::onenote::try_extract_onenote(Some(path), &bytes) {
        let md = res.map_err(|e| format!("Could not read OneNote file:\n{path}\n\n{e}"))?;
        let stats = compute_stats(&md);
        return Ok((md, Encoding::Utf8, LineEnding::Lf, stats, true));
    }
    let (text, encoding, line_ending, stats) = fast_decode_owned(bytes, force_enc);
    Ok((text, encoding, line_ending, stats, false))
}

#[inline(never)]
pub(crate) fn load_file_worker(
    path: &str,
    force_enc: Option<Encoding>,
    mask_secrets: bool,
) -> Result<LoadedFileData, String> {
    let bytes = std::fs::read(path).map_err(|_| format!("Could not open file:\n{path}"))?;
    let (mut text, encoding, line_ending, mut stats, read_only) =
        decode_file_for_tab(path, bytes, force_enc)?;
    let mut dirty = false;
    if !read_only && is_dot_log(&text) {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format_local_timestamp());
        text.push('\n');
        stats = compute_stats(&text);
        dirty = true;
    }
    let title = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_owned();
    let format = detect_format(Some(path), &text);
    let target_mode = initial_view_mode(format, text.len());
    let (doc, outline) = if target_mode != ReaderMode::Source {
        let parsed = parse_reader_document_with_options(&text, Some(path), mask_secrets);
        let ol = extract_outline(&parsed);
        (Some(parsed), ol)
    } else {
        (None, Vec::new())
    };
    let undo = if is_large_file(text.len()) {
        UndoStack::new_empty()
    } else {
        UndoStack::new(text.clone())
    };
    let file_stamp = FileStamp::read_from_path(path);
    Ok(LoadedFileData {
        path: path.to_owned(),
        title,
        text,
        encoding,
        line_ending,
        stats,
        dirty,
        format,
        target_mode,
        doc,
        outline,
        undo,
        file_stamp,
        read_only,
    })
}

/// Paints a crisp 3dp DPI-scaled Fluent 2 accent progress bar along the bottom edge of `host_rect`
/// using true per-channel RGB blending so fade-out is silky smooth with zero color-snap flicker.
pub(crate) fn paint_load_bar(
    hdc: HDC,
    host_rect: RECT,
    frame: LoadBarFrame,
    palette: &Palette,
    dpi: u32,
) {
    if !frame.visible || frame.opacity <= 0.02 {
        return;
    }
    let width = (host_rect.right - host_rect.left).max(1);
    let bar_h = scale_dp(3, dpi).max(2);
    let top = (host_rect.bottom - bar_h).max(host_rect.top);
    let left = host_rect.left + ((width as f32) * frame.start_frac).round() as i32;
    let right = host_rect.left + ((width as f32) * frame.end_frac).round() as i32;
    if right <= left {
        return;
    }
    let track_r = RECT {
        left: host_rect.left,
        top,
        right: host_rect.right,
        bottom: host_rect.bottom,
    };
    let fill_r = RECT {
        left: left.clamp(host_rect.left, host_rect.right),
        top,
        right: right.clamp(host_rect.left, host_rect.right),
        bottom: host_rect.bottom,
    };
    let base_fg = if frame.reduced_motion {
        palette.text_muted
    } else {
        palette.accent
    };
    let track_color = blend_colorref(palette.surface_bg, palette.border, frame.opacity * 0.75);
    let fill_color = blend_colorref(palette.surface_bg, base_fg, frame.opacity);
    unsafe {
        crate::win32::fluent_draw::fill_solid_rect(hdc, &track_r, track_color);
        crate::win32::fluent_draw::fill_solid_rect(hdc, &fill_r, fill_color);
    }
}
