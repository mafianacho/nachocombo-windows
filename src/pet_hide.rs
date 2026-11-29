//! Nacho Pet steps aside while a full-screen app plays media (NACHO-1961). What decides (the condition, the delays, which
//! media session counts) is `core::pet::fullscreen_hide`, tested on any OS; this file is the Windows part: it asks
//! Windows what plays, and hides and shows the windows.
//!
//! * Media is read from the system's media session list (`GlobalSystemMediaTransportControlsSessionManager`, the list
//!   the volume flyout shows). Browsers, players and store apps put their video there and move it to "paused" when the
//!   video stops. No permission, no install, no registry write and no prompt: any desktop app may read the list.
//! * It is asked only while a full-screen app is in front (about every two seconds), on a short-lived worker thread: a
//!   slow answer never blocks the UI thread.
//! * Hiding is `SW_HIDE` on the pet, the chat bubble and the selection bar; showing is `SW_SHOWNOACTIVATE` on the same
//!   windows. Nothing is destroyed, moved, saved or disconnected: the chat keeps its text, its scroll position and its
//!   connection, and everything is back where it was. The state lives here, not in the settings.
//! * "Hide Nacho" and turning the gadget off destroy the pet window and stop the timer, so a window hidden here can never
//!   be brought back behind the user's back.
use crate::app::app;
use crate::core::pet::fullscreen_hide::hide_timing::TICK_MS;
use crate::core::pet::fullscreen_hide::{media_plays_in_front_app, PetFullScreenHide, PetMediaSession};
use crate::pet_ui::{self as pet, Event};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const T_HIDE: usize = 5;

/// What the pet keeps of this between frames; ends with the pet.
#[derive(Default)]
pub struct HideShell {
    core: PetFullScreenHide,
    /// The windows are hidden by this module right now.
    applied: bool,
    /// The chat bubble and the selection bar this module hid (shown again only if it is still the same window).
    chat: Option<isize>,
    bar: Option<isize>,
    last: Option<MediaReading>,
}

/// The last answer of Windows, for the debug state (`state.json`).
pub struct MediaReading {
    playing: bool,
    sessions: Vec<(String, bool)>,
    front: Option<String>,
    failed: bool,
}

/// With the pet window.
pub fn start(hwnd: HWND) {
    unsafe { SetTimer(Some(hwnd), T_HIDE, TICK_MS, None); }
}

pub fn is_hidden() -> bool { app().pet.hide.applied }

/// A window made while the pet is stepping aside (the selection bar) stays hidden and comes back with the pet.
pub fn keep_hidden(window: isize) { app().pet.hide.bar = Some(window); }

/// The timer: one look at the front window, one step of the state machine, and the windows follow it.
pub fn on_timer() {
    let p = &mut app().pet;
    if p.pet_hwnd().is_none() { return; }
    let full_screen = pet::full_screen_app_in_front();
    let interacting = pet::interacting();
    let moved = p.gate.full_screen_app_in_front != full_screen;
    p.gate.full_screen_app_in_front = full_screen;
    let tick = p.hide.core.tick(pet::mono_secs(), full_screen, interacting);
    if tick.check_media { ask_media(); }
    apply(tick.hidden);
    // A full-screen app in front stops the frames (and its end starts them again) right away.
    if moved { pet::request_frames(); }
}

/// The user opens the chat (or anything else that needs the pet): everything is back at once, without waiting for the
/// delay. A full-screen video still playing hides it again after the hide delay.
pub fn reveal() {
    if !pet::is_running() { return; }
    app().pet.hide.core.reveal();
    apply(false);
}

fn apply(hidden: bool) {
    let p = &mut app().pet;
    if hidden == p.hide.applied { return; }
    let Some(pet_hwnd) = p.pet_hwnd() else { return };
    p.hide.applied = hidden;
    p.gate.window_visible = !hidden;
    unsafe {
        if hidden {
            let _ = ShowWindow(pet_hwnd, SW_HIDE);
            if let Some(h) = p.chat.hwnd { if hide_window(h) { p.hide.chat = Some(h); } }
            if let Some(h) = crate::pet_selection::bar_hwnd() { if hide_window(h) { p.hide.bar = Some(h); } }
        } else {
            let _ = ShowWindow(pet_hwnd, SW_SHOWNOACTIVATE);
            if let Some(h) = p.hide.chat.take() { if p.chat.hwnd == Some(h) { show_window(h); } }
            if let Some(h) = p.hide.bar.take() { if crate::pet_selection::bar_hwnd() == Some(h) { show_window(h); } }
        }
    }
    if !hidden {
        pet::render_pet();
        pet::follow_pet();
    }
    pet::request_frames();
}

unsafe fn hide_window(h: isize) -> bool {
    let w = HWND(h as *mut _);
    if !IsWindowVisible(w).as_bool() { return false; }
    let _ = ShowWindow(w, SW_HIDE);
    true
}

unsafe fn show_window(h: isize) { let _ = ShowWindow(HWND(h as *mut _), SW_SHOWNOACTIVATE); }

// ---------- what plays ----------

/// One question is out at a time: a slow answer is not asked again behind it.
static ASKING: AtomicBool = AtomicBool::new(false);

fn ask_media() {
    if ASKING.swap(true, Ordering::AcqRel) { return; }
    let front = front_program();
    std::thread::spawn(move || {
        let reading = read_sessions(front);
        ASKING.store(false, Ordering::Release);
        pet::push(Event::Media(Box::new(reading)));
    });
}

/// The answer, on the UI thread.
pub fn on_media(reading: Box<MediaReading>) {
    let p = &mut app().pet;
    p.hide.core.media_result(reading.playing);
    p.hide.last = Some(*reading);
}

/// The file name of the program the front window belongs to ("chrome.exe"); `None` when Windows does not say.
fn front_program() -> Option<String> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() { return None; }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 { return None; }
        crate::pet_selection::exe_of(pid)
    }
}

fn read_sessions(front: Option<String>) -> MediaReading {
    match sessions() {
        Ok(list) => MediaReading {
            playing: media_plays_in_front_app(&list, front.as_deref()),
            sessions: list.into_iter().map(|s| (s.source_app_id, s.playing)).collect(),
            front,
            failed: false,
        },
        // No media list (an old Windows, a service that is down): nothing is known to play, so the pet stays.
        Err(_) => MediaReading { playing: false, sessions: vec![], front, failed: true },
    }
}

fn sessions() -> windows::core::Result<Vec<PetMediaSession>> {
    use windows::Media::Control::{GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status};
    let _com = crate::pet_selection::ComGuard::init();
    let manager = Manager::RequestAsync()?.join()?;
    let mut out = vec![];
    for s in manager.GetSessions()? {
        let (Ok(id), Ok(info)) = (s.SourceAppUserModelId(), s.GetPlaybackInfo()) else { continue };
        let Ok(status) = info.PlaybackStatus() else { continue };
        out.push(PetMediaSession { source_app_id: id.to_string(), playing: status == Status::Playing });
    }
    Ok(out)
}

/// Phases and counts; the programs' names only when the app was started for debugging (`--debug-ctl`).
pub fn diagnostics() -> serde_json::Value {
    let h = &app().pet.hide;
    let mut v = serde_json::json!({
        "hidden": h.applied, "decided": h.core.is_hidden(),
        "mediaPlaying": h.last.as_ref().map(|r| r.playing), "mediaListFailed": h.last.as_ref().map(|r| r.failed),
        "sessions": h.last.as_ref().map(|r| r.sessions.len()), "sessionsPlaying": h.last.as_ref().map(|r| r.sessions.iter().filter(|s| s.1).count()),
    });
    if app().debug_ctl {
        if let Some(r) = &h.last { v["list"] = r.sessions.iter().map(|(id, playing)| serde_json::json!({ "id": id, "playing": playing })).collect(); v["front"] = r.front.clone().into(); }
    }
    v
}
