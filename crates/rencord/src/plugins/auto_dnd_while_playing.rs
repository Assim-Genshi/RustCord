//! Native Rencord port of AutoDNDWhilePlaying.

use crate::{Category, Plugin, PluginMeta, SettingDef};

pub const ID: &str = "AutoDNDWhilePlaying";

pub struct AutoDNDWhilePlaying;

impl Plugin for AutoDNDWhilePlaying {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: ID,
            name: ID,
            description: "Set a chosen status while a detected game is running; restore it afterward. Requires Detect Running Games.",
            authors: &["RustCord", "blvckangel"],
            vencord_equivalent: Some(ID),
            default_enabled: false,
            category: Category::Utility,
        }
    }

    fn settings(&self) -> Vec<SettingDef> {
        vec![SettingDef::select("statusToSet", "Status while playing", "Invisible is never changed automatically if already selected.", "dnd", &[
            ("online", "Online"), ("idle", "Idle"), ("dnd", "Do Not Disturb"), ("invisible", "Invisible"),
        ])]
    }
}
