//! Port of Vencord's AutoDNDWhilePlaying: another status while a game runs,
//! and yours back when it ends.

use crate::{Category, Plugin, PluginMeta, SettingDef};
use discord::model::Id;

pub const ID: &str = "AutoDNDWhilePlaying";
/// The setting: the status while you play.
pub const STATUS: &str = "statusToSet";

pub struct AutoDNDWhilePlaying;

impl Plugin for AutoDNDWhilePlaying {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: ID,
            name: ID,
            description: "Changes your status while a game is running and puts yours back afterwards. Needs Detect Running Games.",
            authors: &["RustCord", "blvckangel"],
            vencord_equivalent: Some(ID),
            default_enabled: false,
            category: Category::Utility,
        }
    }

    fn settings(&self) -> Vec<SettingDef> {
        vec![SettingDef::select(STATUS, "Status while playing", "Your status stays as it is while you're invisible.", "dnd", &[
            ("online", "Online"),
            ("idle", "Idle"),
            ("dnd", "Do Not Disturb"),
            ("invisible", "Invisible"),
        ])]
    }
}

/// A status the plugin changed: whose, from what and to what. RustCord keeps
/// it on disk, so yours comes back even when RustCord was closed mid-game.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Changed {
    pub account: Id,
    pub before: String,
    pub to: String,
}

/// One look at the game and your status: the status to set now, if any.
/// `playing` is None until it's known whether a game runs. `seen` says this
/// game was already dealt with, so a status you pick while you play stays.
pub fn step(seen: &mut bool, changed: &mut Option<Changed>, me: Id, current: &str, playing: Option<bool>, to: &str) -> Option<String> {
    // Changed by hand (or refused by Discord) since: nothing to put back.
    if changed.as_ref().is_some_and(|c| c.account == me && c.to != current) {
        *changed = None;
    }
    if !playing? {
        *seen = false;
        return changed.take_if(|c| c.account == me).map(|c| c.before);
    }
    let first = !std::mem::replace(seen, true);
    match changed {
        Some(c) if c.account == me => {
            // Another status picked in the plugin's settings.
            let other = c.to != to;
            c.to = to.into();
            other.then(|| to.into())
        }
        _ if first && current != to && current != "invisible" => {
            *changed = Some(Changed { account: me, before: current.into(), to: to.into() });
            Some(to.into())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: Id = Id(1);

    #[test]
    fn a_game_changes_the_status_and_its_end_puts_it_back() {
        let (mut seen, mut changed) = (false, None);
        let mut look = |current: &str, playing| step(&mut seen, &mut changed, ME, current, playing, "dnd");
        assert_eq!(look("online", None), None, "not known yet");
        assert_eq!(look("online", Some(false)), None);
        assert_eq!(look("online", Some(true)).as_deref(), Some("dnd"));
        assert_eq!(look("dnd", Some(true)), None);
        assert_eq!(look("dnd", Some(false)).as_deref(), Some("online"));
        assert_eq!(look("online", Some(false)), None, "once");
    }

    #[test]
    fn a_status_picked_while_playing_stays() {
        let (mut seen, mut changed) = (false, None);
        assert!(step(&mut seen, &mut changed, ME, "online", Some(true), "dnd").is_some());
        assert_eq!(step(&mut seen, &mut changed, ME, "idle", Some(true), "dnd"), None);
        assert_eq!(step(&mut seen, &mut changed, ME, "idle", Some(false), "dnd"), None);
        assert_eq!(changed, None);
        // Already on it, or invisible: nothing to change or to put back.
        for current in ["dnd", "invisible"] {
            assert_eq!(step(&mut seen, &mut changed, ME, current, Some(true), "dnd"), None);
            assert_eq!(step(&mut seen, &mut changed, ME, current, Some(false), "dnd"), None);
        }
    }

    #[test]
    fn a_restart_in_the_middle_of_a_game_keeps_what_to_put_back() {
        let (mut seen, mut changed) = (false, None);
        assert!(step(&mut seen, &mut changed, ME, "idle", Some(true), "dnd").is_some());
        seen = false;
        assert_eq!(step(&mut seen, &mut changed, ME, "dnd", None, "dnd"), None);
        assert_eq!(step(&mut seen, &mut changed, ME, "dnd", Some(true), "dnd"), None, "still playing");
        // Another account signed in: its status is its own.
        assert_eq!(step(&mut seen, &mut changed, Id(2), "dnd", Some(false), "dnd"), None);
        assert_eq!(step(&mut seen, &mut changed, ME, "dnd", Some(false), "dnd").as_deref(), Some("idle"));
    }

    #[test]
    fn another_status_in_the_settings_applies_at_once() {
        let (mut seen, mut changed) = (false, None);
        assert!(step(&mut seen, &mut changed, ME, "online", Some(true), "dnd").is_some());
        assert_eq!(step(&mut seen, &mut changed, ME, "dnd", Some(true), "idle").as_deref(), Some("idle"));
        assert_eq!(step(&mut seen, &mut changed, ME, "idle", Some(false), "idle").as_deref(), Some("online"));
    }
}
