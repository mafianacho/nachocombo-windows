//! When Nacho Pet steps aside: only while a full-screen app is in front AND it plays media (a film, a video call, a
//! stream). A full-screen document, slide show or game keeps the pet on screen (it only stops moving, see
//! `PetAnimationGate`). Pure decisions with the clock passed in; the Win32 shell (`pet_hide.rs`) asks the OS and hides
//! and shows the windows. Time is seconds on any steady clock.

/// Seconds, unless the name says otherwise.
pub mod hide_timing {
    /// The pet hides when the condition has held this long (a window passing through full screen does not count).
    pub const HIDE_AFTER: f64 = 1.0;
    /// The pet comes back when the condition has been gone this long (a track change or a stall does not count).
    pub const SHOW_AFTER: f64 = 1.0;
    /// While a full-screen app is in front, Windows is asked whether media plays this often. Not otherwise.
    pub const MEDIA_CHECK_EVERY: f64 = 1.0;
    /// How often the shell calls `PetFullScreenHide::tick`, in milliseconds.
    pub const TICK_MS: u32 = 500;
}

use hide_timing::*;

/// A media session of Windows (an entry of the system's "now playing" list): whose it is and whether it plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetMediaSession {
    /// The AppUserModelId of the app that owns the session ("Chrome", "MSEdge", "Spotify.exe", …).
    pub source_app_id: String,
    pub playing: bool,
}

/// What one tick decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HideTick {
    pub hidden: bool,
    /// The shell should ask Windows now and answer with [`PetFullScreenHide::media_result`].
    pub check_media: bool,
}

/// The condition that hides the pet, before any delay: a full-screen app in front, media playing, and nobody touching
/// the pet (dragging it, talking to it, typing in its chat).
pub fn wants_hidden(full_screen_app_in_front: bool, media_playing: bool, interacting: bool) -> bool {
    full_screen_app_in_front && media_playing && !interacting
}

/// The hide state of the pet. Lives with the pet; the shell calls [`tick`](Self::tick) every `TICK_MS` and acts on
/// `hidden` when it changes.
#[derive(Clone, Debug, Default)]
pub struct PetFullScreenHide {
    hidden: bool,
    /// Since when the wanted state differs from the shown one.
    pending_since: Option<f64>,
    /// What Windows last said about media in the full-screen app (false until it answers).
    playing: bool,
    /// When Windows was last asked. `Some` exactly while a full-screen app is in front.
    last_check: Option<f64>,
}

impl PetFullScreenHide {
    pub fn new() -> Self { Self::default() }

    pub fn is_hidden(&self) -> bool { self.hidden }

    /// `full_screen` is the existing full-screen test; `interacting` is the user touching the pet.
    pub fn tick(&mut self, now: f64, full_screen: bool, interacting: bool) -> HideTick {
        if !full_screen {
            self.playing = false;
            self.last_check = None;
        }
        let check_media = full_screen && self.last_check.is_none_or(|t| now - t >= MEDIA_CHECK_EVERY);
        if check_media { self.last_check = Some(now); }
        if interacting {
            self.reveal();
        } else {
            let want = wants_hidden(full_screen, self.playing, false);
            if want == self.hidden {
                self.pending_since = None;
            } else {
                let since = *self.pending_since.get_or_insert(now);
                if now - since >= if want { HIDE_AFTER } else { SHOW_AFTER } {
                    self.hidden = want;
                    self.pending_since = None;
                }
            }
        }
        HideTick { hidden: self.hidden, check_media }
    }

    /// The answer to a `check_media`. One that arrives after the full-screen app left belongs to that app: dropped.
    pub fn media_result(&mut self, playing: bool) {
        if self.last_check.is_some() { self.playing = playing; }
    }

    /// Shows the pet at once (the user opened the chat, touched the pet). A condition that still holds hides it again
    /// after the hide delay.
    pub fn reveal(&mut self) {
        self.hidden = false;
        self.pending_since = None;
    }
}

/// Windows hosts its store apps in this program: the full-screen window says nothing about which app it is.
const APP_HOST: &str = "applicationframehost";

/// True when a media session that plays belongs to the full-screen app (`front_exe`: its file name, "chrome.exe").
/// Music in the background of a slide show does not hide the pet. When the program cannot be named (`None`: Windows
/// would not say) or is the store apps' host, any playing session counts. Nacho Combo's own sessions never count.
pub fn media_plays_in_front_app(sessions: &[PetMediaSession], front_exe: Option<&str>) -> bool {
    sessions.iter().filter(|s| s.playing && !is_nacho_combo(&s.source_app_id)).any(|s| match front_exe {
        None => true,
        Some(exe) if program_stem(exe) == APP_HOST => true,
        Some(exe) => source_belongs_to(&s.source_app_id, exe),
    })
}

fn is_nacho_combo(source_app_id: &str) -> bool { source_app_id.to_lowercase().contains("nachocombo") }

/// "Chrome.EXE" -> "chrome".
fn program_stem(exe: &str) -> String {
    let lower = exe.trim().to_lowercase();
    lower.strip_suffix(".exe").map(str::to_string).unwrap_or(lower)
}

/// The id a browser or player gives its media session holds the program's name ("msedge.exe" as measured for Edge,
/// "Chrome", "Spotify.exe", "Chrome.<user hash>"), except Firefox, which names itself by a 16 digit install hash.
fn source_belongs_to(source_app_id: &str, exe: &str) -> bool {
    let (id, stem) = (source_app_id.trim().to_lowercase(), program_stem(exe));
    if id.is_empty() || stem.is_empty() { return false; }
    id.contains(&stem) || (stem == "firefox" && id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::hide_timing::*;
    use super::*;

    /// One shell tick with the answer of Windows delivered at once (the same instant), then the decision.
    fn step(h: &mut PetFullScreenHide, now: f64, full_screen: bool, playing: bool, interacting: bool) -> bool {
        h.tick(now, full_screen, interacting);
        if full_screen { h.media_result(playing); }
        h.tick(now, full_screen, interacting).hidden
    }

    fn session(id: &str, playing: bool) -> PetMediaSession { PetMediaSession { source_app_id: id.into(), playing } }

    #[test]
    fn the_condition_table_hides_only_full_screen_and_playing_and_not_touched() {
        for fs in [false, true] {
            for playing in [false, true] {
                for touched in [false, true] {
                    let want = fs && playing && !touched;
                    assert_eq!(wants_hidden(fs, playing, touched), want, "full screen {fs}, playing {playing}, touched {touched}");
                }
            }
        }
    }

    #[test]
    fn a_full_screen_app_that_plays_nothing_never_hides_the_pet() {
        let mut h = PetFullScreenHide::new();
        for i in 0..200 { assert!(!step(&mut h, i as f64 * 0.5, true, false, false), "document, slides or a paused video at {i}"); }
    }

    #[test]
    fn media_in_a_window_never_hides_the_pet() {
        let mut h = PetFullScreenHide::new();
        for i in 0..200 { assert!(!step(&mut h, i as f64 * 0.5, false, true, false), "a music player in a window at {i}"); }
    }

    #[test]
    fn it_hides_only_after_the_condition_held_for_the_hide_delay() {
        let mut h = PetFullScreenHide::new();
        assert!(!step(&mut h, 10.0, true, true, false), "the moment it starts");
        assert!(!step(&mut h, 10.0 + HIDE_AFTER - 0.01, true, true, false), "0.99 s");
        assert!(step(&mut h, 10.0 + HIDE_AFTER, true, true, false), "1.0 s");
        assert!(step(&mut h, 20.0, true, true, false), "and stays hidden");
    }

    #[test]
    fn it_comes_back_only_after_the_condition_was_gone_for_the_show_delay() {
        let mut h = PetFullScreenHide::new();
        step(&mut h, 0.0, true, true, false);
        assert!(step(&mut h, HIDE_AFTER, true, true, false));
        let paused = 10.0;
        assert!(step(&mut h, paused, true, false, false), "paused: still hidden at first");
        assert!(step(&mut h, paused + SHOW_AFTER - 0.01, true, false, false), "0.99 s");
        assert!(!step(&mut h, paused + SHOW_AFTER, true, false, false), "1.0 s");
        assert!(!step(&mut h, paused + 30.0, true, false, false), "and stays shown");
    }

    #[test]
    fn leaving_full_screen_brings_it_back_after_the_show_delay() {
        let mut h = PetFullScreenHide::new();
        step(&mut h, 0.0, true, true, false);
        assert!(step(&mut h, HIDE_AFTER, true, true, false));
        assert!(step(&mut h, 5.0, false, true, false));
        assert!(!step(&mut h, 5.0 + SHOW_AFTER, false, true, false));
    }

    #[test]
    fn a_short_flicker_changes_nothing() {
        // shown pet: the condition comes and goes within the hide delay, many times
        let mut h = PetFullScreenHide::new();
        let mut t = 0.0;
        for _ in 0..20 {
            assert!(!step(&mut h, t, true, true, false));
            t += HIDE_AFTER - 0.2;
            assert!(!step(&mut h, t, true, true, false));
            t += 0.1;
            assert!(!step(&mut h, t, true, false, false), "it ended before the delay");
            t += 0.1;
        }
        // hidden pet: the condition ends and comes back within the show delay, many times
        let mut h = PetFullScreenHide::new();
        step(&mut h, 0.0, true, true, false);
        assert!(step(&mut h, HIDE_AFTER, true, true, false));
        let mut t = 10.0;
        for _ in 0..20 {
            assert!(step(&mut h, t, true, false, false));
            t += SHOW_AFTER - 0.2;
            assert!(step(&mut h, t, true, false, false));
            t += 0.1;
            assert!(step(&mut h, t, true, true, false), "it came back before the delay");
            t += 0.1;
        }
    }

    #[test]
    fn the_user_touching_the_pet_wins_at_once() {
        let mut h = PetFullScreenHide::new();
        for i in 0..40 { assert!(!step(&mut h, i as f64 * 0.5, true, true, true), "never hides while touched ({i})"); }
        let mut h = PetFullScreenHide::new();
        step(&mut h, 0.0, true, true, false);
        assert!(step(&mut h, HIDE_AFTER, true, true, false));
        assert!(!step(&mut h, HIDE_AFTER + 0.125, true, true, true), "touched: back without waiting for the show delay");
        assert!(!step(&mut h, HIDE_AFTER + 0.25 - 0.125, true, true, true));
        assert!(!step(&mut h, HIDE_AFTER + 0.25, true, true, false), "the hide delay starts over after the touch");
        assert!(step(&mut h, HIDE_AFTER + 0.25 + HIDE_AFTER, true, true, false));
    }

    #[test]
    fn windows_is_asked_only_while_full_screen_and_every_second() {
        let mut h = PetFullScreenHide::new();
        for i in 0..100 { assert!(!h.tick(i as f64 * 0.5, false, false).check_media, "not full screen: nothing is asked ({i})"); }
        let mut asked = vec![];
        for i in 0..24 {
            let now = 100.0 + i as f64 * 0.5;
            if h.tick(now, true, false).check_media { asked.push(now); }
        }
        let want: Vec<f64> = (0..12).map(|i| 100.0 + i as f64 * MEDIA_CHECK_EVERY).collect();
        assert_eq!(asked, want, "at once, then every {MEDIA_CHECK_EVERY} s");
        assert!(!h.tick(112.0, false, false).check_media, "full screen ended");
        assert!(h.tick(112.5, true, false).check_media, "a new full screen app is asked at once");
    }

    #[test]
    fn the_answer_of_windows_counts_from_the_next_tick() {
        let mut h = PetFullScreenHide::new();
        let first = h.tick(0.0, true, false);
        assert!(first.check_media && !first.hidden);
        h.media_result(true);
        assert!(!h.tick(0.5, true, false).hidden);
        assert!(h.tick(0.5 + HIDE_AFTER, true, false).hidden);
    }

    #[test]
    fn a_late_answer_from_before_full_screen_ended_is_dropped() {
        let mut h = PetFullScreenHide::new();
        h.tick(0.0, true, false);
        h.tick(0.5, false, false); // full screen ended while the question was out
        h.media_result(true); // the answer arrives now
        for i in 0..10 {
            // a new full screen app: the old "playing" must not leak into it
            let now = 1.0 + i as f64 * 0.1;
            assert!(!h.tick(now, true, false).hidden, "no answer yet for the new one ({i})");
        }
    }

    #[test]
    fn revealing_shows_at_once_and_a_still_true_condition_hides_it_again_after_the_delay() {
        let mut h = PetFullScreenHide::new();
        step(&mut h, 0.0, true, true, false);
        assert!(step(&mut h, HIDE_AFTER, true, true, false));
        h.reveal();
        assert!(!h.is_hidden());
        assert!(!step(&mut h, 5.0, true, true, false));
        assert!(step(&mut h, 5.0 + HIDE_AFTER, true, true, false));
        let mut shown = PetFullScreenHide::new();
        shown.reveal();
        assert!(!shown.is_hidden(), "nothing to reveal is fine");
    }

    #[test]
    fn only_the_session_of_the_app_in_front_counts() {
        let spotify = session("Spotify.exe", true);
        let chrome = session("Chrome", true);
        assert!(media_plays_in_front_app(&[chrome.clone()], Some("chrome.exe")));
        assert!(!media_plays_in_front_app(&[spotify.clone()], Some("chrome.exe")), "music in the background of a full-screen browser");
        assert!(!media_plays_in_front_app(&[spotify.clone()], Some("POWERPNT.EXE")), "music behind a full-screen slide show");
        assert!(media_plays_in_front_app(&[spotify, chrome], Some("chrome.exe")), "the browser plays too");
        assert!(!media_plays_in_front_app(&[session("Chrome", false)], Some("chrome.exe")), "paused");
        assert!(!media_plays_in_front_app(&[], Some("chrome.exe")), "no session at all");
    }

    #[test]
    fn browsers_and_players_are_told_apart_by_their_ids() {
        let cases = [
            ("chrome.exe", "Chrome", true),
            ("chrome.exe", "Chrome.5EOPFQ6Z3SN4DQ2SNWXZ5G6U6A", true), // a per-user Chrome install
            ("msedge.exe", "msedge.exe", true), // measured: Windows 10 19045 + Edge, YouTube playing full screen
            ("msedge.exe", "MSEdge", true),
            ("brave.exe", "Brave", true),
            ("vivaldi.exe", "Vivaldi", true),
            ("opera.exe", "Opera", true),
            ("Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", true),
            ("vlc.exe", "vlc.exe", true),
            ("firefox.exe", "308046B0AF4A39CB", true), // Firefox names itself by an install hash
            ("chrome.exe", "MSEdge", false),
            ("msedge.exe", "Chrome", false),
            ("firefox.exe", "Chrome", false),
            ("chrome.exe", "308046B0AF4A39CB", false),
            ("chrome.exe", "", false),
            ("", "Chrome", false),
        ];
        for (exe, id, want) in cases {
            assert_eq!(media_plays_in_front_app(&[session(id, true)], Some(exe)), want, "{exe} vs {id}");
        }
    }

    #[test]
    fn a_program_that_cannot_be_named_accepts_any_playing_session() {
        // Windows apps run inside ApplicationFrameHost; a program Windows will not name leaves nothing to compare.
        assert!(media_plays_in_front_app(&[session("Microsoft.ZuneVideo_8wekyb3d8bbwe!Microsoft.ZuneVideo", true)], Some("ApplicationFrameHost.exe")));
        assert!(media_plays_in_front_app(&[session("Anything", true)], None));
        assert!(!media_plays_in_front_app(&[session("Anything", false)], None), "but never a paused one");
        assert!(!media_plays_in_front_app(&[], Some("ApplicationFrameHost.exe")));
    }

    #[test]
    fn nacho_combo_itself_is_never_the_media() {
        assert!(!media_plays_in_front_app(&[session("NachoCombo.exe", true)], None));
        assert!(!media_plays_in_front_app(&[session("NachoCombo.exe", true)], Some("ApplicationFrameHost.exe")));
        assert!(!media_plays_in_front_app(&[session("NachoCombo", true)], Some("NachoCombo.exe")));
    }
}
