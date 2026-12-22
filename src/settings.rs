//! Difficulty settings, as the game's GameDifficultyHandler holds them: one selected value ID per
//! setting, in the order of config/difficulty_settings.cfg.

use crate::data::{Configs, PRESETS};
use anyhow::{Result, bail};
use std::collections::HashMap;

pub const S_AMMO: i32 = 3;
pub const S_RESOURCES: i32 = 4;
pub const S_TRAPS: i32 = 5;
pub const S_RAT_CORPSES: i32 = 16;
pub const S_INVENTORY: i32 = 18;
pub const S_HARDCORE_HEALTH: i32 = 20;
pub const S_FUSES: i32 = 27;
pub const S_POWERED_BOXES: i32 = 28;
pub const S_REVOLVER_LOCKER: i32 = 30;
pub const S_RANDOM_LOCKERS: i32 = 31;
pub const S_FUEL_LOCK: i32 = 35;

/// The settings that change what the randomizer does, shown in the app.
pub const RELEVANT: [i32; 11] = [
    S_RESOURCES, S_AMMO, S_TRAPS, S_RAT_CORPSES, S_INVENTORY, S_HARDCORE_HEALTH, S_FUSES, S_POWERED_BOXES,
    S_RANDOM_LOCKERS, S_FUEL_LOCK, S_REVOLVER_LOCKER,
];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub selected: HashMap<i32, i32>,
    pub new_game_plus: bool,
}

impl Settings {
    pub fn preset(cfg: &Configs, preset: usize, new_game_plus: bool) -> Settings {
        let selected = cfg.difficulty.iter().map(|e| (e.id, e.presets[preset.min(4)].max(0))).collect();
        Settings { selected, new_game_plus }
    }

    /// The mod's "settings a,b,c,..." list (from BunkerCoop.log): value IDs in config-file order.
    pub fn from_id_list(cfg: &Configs, list: &str, new_game_plus: bool) -> Result<Settings> {
        let ids: Vec<i32> = list.split(',').map(|s| s.trim().parse::<i32>()).collect::<Result<_, _>>()?;
        if ids.len() != cfg.difficulty.len() {
            bail!("expected {} setting values, got {}", cfg.difficulty.len(), ids.len());
        }
        let selected = cfg.difficulty.iter().zip(ids).map(|(e, v)| (e.id, v)).collect();
        Ok(Settings { selected, new_game_plus })
    }

    pub fn id_list(&self, cfg: &Configs) -> String {
        cfg.difficulty.iter().map(|e| self.sel(e.id).to_string()).collect::<Vec<_>>().join(",")
    }

    pub fn matching_preset(&self, cfg: &Configs) -> Option<usize> {
        (0..PRESETS.len()).find(|&p| cfg.difficulty.iter().all(|e| self.sel(e.id) == e.presets[p].max(0)))
    }

    pub fn sel(&self, id: i32) -> i32 {
        self.selected.get(&id).copied().unwrap_or(0)
    }

    fn raw(&self, cfg: &Configs, id: i32) -> Option<String> {
        let e = cfg.difficulty.iter().find(|e| e.id == id)?;
        let s = self.sel(id);
        e.values.iter().find(|v| v.id == s).map(|v| v.value.clone())
    }

    pub fn f(&self, cfg: &Configs, id: i32) -> f32 {
        self.raw(cfg, id).and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
    }
    pub fn i(&self, cfg: &Configs, id: i32) -> i32 {
        self.raw(cfg, id).and_then(|v| v.trim().parse::<f64>().ok()).map(|v| v as i32).unwrap_or(0)
    }
    pub fn b(&self, _cfg: &Configs, id: i32) -> bool {
        self.sel(id) == 1
    }
}
