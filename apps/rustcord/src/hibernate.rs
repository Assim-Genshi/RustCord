//! Game Mode / Tray Hibernation (#374): when enabled in Settings → System,
//! RustCord pauses its interface after [`TRAY_GRACE`] minimized to the tray
//! (or hidden in the notification area), or at once while a fullscreen game
//! is in front (`hibernate_on_game`). While hibernated the UI is not drawn
//! and decoded pictures, GIFs, videos and textures are let go. Voice calls,
//! the Gateway, sounds, notifications and Rich Presence are untouched, and
//! the next frame after the window is shown (or the game leaves the front)
//! draws the interface again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long RustCord waits after being minimized or hidden before it
/// hibernates, so a quick look at the tray doesn't release everything.
pub const TRAY_GRACE: Duration = Duration::from_secs(15);

/// Whether the interface is hibernated right now (read by the animation
/// flags and the UI).
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub(crate) fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// What the state machine decided for one look at the minimal state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update {
    /// Whether RustCord is hibernated now.
    pub hibernated: bool,
    /// It just entered or left hibernation.
    pub changed: bool,
    /// When the tray grace period ends (a repaint is due then), if waiting.
    pub deadline: Option<Instant>,
}

/// The hibernation state: whether it is active, and since when the window
/// has been minimized or hidden in the tray.
#[derive(Default)]
pub struct State {
    hibernated: bool,
    tray_since: Option<Instant>,
}

impl State {
    pub fn hibernated(&self) -> bool {
        self.hibernated
    }

    /// One look: `enabled` is the master setting, `on_game` the fullscreen
    /// game toggle, `minimized` says the window is in the tray or minimized,
    /// and `game` says a game is in the window in front.
    pub fn update(
        &mut self,
        enabled: bool,
        on_game: bool,
        minimized: bool,
        game: bool,
        now: Instant,
    ) -> Update {
        if !enabled {
            self.tray_since = None;
            let changed = std::mem::replace(&mut self.hibernated, false);
            return Update {
                hibernated: false,
                changed,
                deadline: None,
            };
        }
        let tray_since = match (minimized, self.tray_since) {
            (true, Some(since)) => since,
            (true, None) => {
                self.tray_since = Some(now);
                now
            }
            (false, _) => {
                self.tray_since = None;
                now
            }
        };
        let tray_due = minimized && now.saturating_duration_since(tray_since) >= TRAY_GRACE;
        let game_due = game && on_game;
        let want = tray_due || game_due;
        let changed = self.hibernated != want;
        self.hibernated = want;
        let deadline = (!self.hibernated && minimized && !game_due)
            .then(|| tray_since.checked_add(TRAY_GRACE))
            .flatten();
        Update {
            hibernated: self.hibernated,
            changed,
            deadline,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_grace_period_in_the_tray() {
        let start = Instant::now();
        let mut state = State::default();
        let first = state.update(true, true, true, false, start);
        assert!(!first.hibernated);
        assert!(!first.changed);
        assert_eq!(first.deadline, start.checked_add(TRAY_GRACE));

        let early = state.update(true, true, true, false, start + Duration::from_secs(5));
        assert!(!early.hibernated);
        assert!(!early.changed);
        assert_eq!(early.deadline, start.checked_add(TRAY_GRACE));

        let mid = state.update(true, true, true, false, start + Duration::from_secs(14));
        assert!(!mid.hibernated);
        assert!(!mid.changed);

        let due = state.update(true, true, true, false, start + TRAY_GRACE);
        assert!(due.hibernated);
        assert!(due.changed);
        assert_eq!(due.deadline, None);

        let still = state.update(
            true,
            true,
            true,
            false,
            start + TRAY_GRACE + Duration::from_secs(10),
        );
        assert!(still.hibernated);
        assert!(!still.changed);
        assert_eq!(still.deadline, None);
    }

    #[test]
    fn shows_the_window_and_wakes_at_once() {
        let start = Instant::now();
        let mut state = State::default();
        state.update(true, true, true, false, start);
        assert!(
            state
                .update(true, true, true, false, start + TRAY_GRACE)
                .hibernated
        );

        let woke = state.update(
            true,
            true,
            false,
            false,
            start + TRAY_GRACE + Duration::from_secs(1),
        );
        assert!(!woke.hibernated);
        assert!(woke.changed);
        assert_eq!(woke.deadline, None);
    }

    #[test]
    fn a_quick_tray_visit_restarts_the_grace_period() {
        let start = Instant::now();
        let mut state = State::default();
        state.update(true, true, true, false, start);
        let shown = state.update(true, true, false, false, start + Duration::from_secs(10));
        assert_eq!(shown.deadline, None);
        let again = state.update(true, true, true, false, start + Duration::from_secs(20));
        assert_eq!(
            again.deadline,
            (start + Duration::from_secs(20)).checked_add(TRAY_GRACE)
        );
        assert!(!again.hibernated);
    }

    #[test]
    fn a_fullscreen_game_hibernates_at_once_and_can_be_switched_off() {
        let start = Instant::now();
        let mut state = State::default();

        let game = state.update(true, true, false, true, start);
        assert!(game.hibernated);
        assert!(game.changed);
        assert_eq!(game.deadline, None);

        let gone = state.update(true, true, false, false, start + Duration::from_secs(1));
        assert!(!gone.hibernated);
        assert!(gone.changed);

        // With the game toggle off the game is ignored.
        let off = state.update(true, false, false, true, start + Duration::from_secs(2));
        assert!(!off.hibernated);
        assert!(!off.changed);

        // And switching the toggle off while hibernated wakes the UI.
        state.update(true, true, false, true, start + Duration::from_secs(3));
        let woke = state.update(true, false, false, true, start + Duration::from_secs(4));
        assert!(!woke.hibernated);
        assert!(woke.changed);
    }

    #[test]
    fn disabling_the_master_switch_wakes_and_forgets_the_tray_timer() {
        let start = Instant::now();
        let mut state = State::default();
        state.update(true, true, true, false, start);
        let disabled = state.update(false, true, true, false, start + Duration::from_secs(5));
        assert!(!disabled.hibernated);
        assert!(!disabled.changed);
        assert_eq!(disabled.deadline, None);

        let enabled_again = state.update(true, true, true, false, start + Duration::from_secs(30));
        assert!(!enabled_again.hibernated);
        assert_eq!(
            enabled_again.deadline,
            (start + Duration::from_secs(30)).checked_add(TRAY_GRACE)
        );
    }

    #[test]
    fn hibernating_in_the_tray_survives_the_game_toggle_off() {
        let start = Instant::now();
        let mut state = State::default();
        state.update(true, true, true, false, start);
        assert!(
            state
                .update(true, true, true, false, start + TRAY_GRACE)
                .hibernated
        );
        let woke = state.update(
            true,
            false,
            true,
            false,
            start + TRAY_GRACE + Duration::from_secs(1),
        );
        assert!(
            woke.hibernated,
            "still in the tray and past the grace period"
        );
        assert!(!woke.changed);
    }
}
