//! The Bunker Co-op randomizer, replayed: a port of the parts of RandomizerHandler.hps (and the
//! other seeded draws of the mod) that decide where things are.
//!
//! The order of random draws is what matters, so the code follows the scripts step by step,
//! including their quirks. Comments name the script function each part comes from.

use crate::data::*;
use crate::rng::{Rng, stage_seed};
use crate::settings::*;

// ----------------------------------------------------------------------------------------------
// Results

#[derive(Clone, Debug)]
pub struct PlacedItem {
    pub ty: usize,
    pub entity: String,
    pub pos: [f32; 3],
    pub room: String,
    pub note: String,
}

#[derive(Clone, Debug)]
pub struct EmptySlot {
    pub ty: usize,
    pub entity: String,
    pub pos: [f32; 3],
}

pub const TRAP_TYPES: [&str; 3] = ["Grenade", "Gas", "Fire"];

#[derive(Clone, Debug)]
pub struct TrapOut {
    pub entity: String,
    pub pos: [f32; 3],
    pub room: String,
    pub kind: Option<usize>,
}

/// A spot on the rat map: a feeding spot (where rats gather, usually at a corpse) or a rat hole.
#[derive(Clone, Debug)]
pub struct RatSpot {
    pub area: String,
    pub pos: [f32; 3],
    pub room: String,
    pub hole: bool,
    /// For a feeding spot: whether rats feed there in this world.
    pub active: bool,
    /// The corpse the randomizer ties this feeding spot to, if any (then `active` depends on the seed).
    pub corpse: Option<String>,
}

pub const PROP_TYPES: [&str; 3] = ["Explosive Barrel", "Brick", "Gas Canister"];
pub const PROP_BRICK: usize = 1;

#[derive(Clone, Debug)]
pub struct PropOut {
    pub kind: usize,
    /// Not randomized ("DoNotRandomize"): always there. Otherwise placed by the randomizer.
    pub fixed: bool,
    pub entity: String,
    pub pos: [f32; 3],
    pub room: String,
}

#[derive(Clone, Debug)]
pub struct CorpseOut {
    pub name: String,
    pub dogtag_file: String,
    pub dogtag: String,
    pub code: Option<(String, i32)>,
    pub pos: Option<[f32; 3]>,
    pub room: String,
}

#[derive(Clone, Debug)]
pub struct LockerOut {
    pub name: String,
    pub level: String,
    pub position_index: i32,
    pub area: String,
    pub pos: Option<[f32; 3]>,
    pub room: String,
    pub code: Option<i32>,
}

#[derive(Clone, Debug)]
pub struct CodeOut {
    pub name: String,
    pub lock: String,
    pub dogtag_file: String,
    pub code: i32,
}

#[derive(Clone, Debug, Default)]
pub struct MapResult {
    pub name: String,
    pub items: Vec<PlacedItem>,
    pub empty_slots: Vec<EmptySlot>,
    pub traps: Vec<TrapOut>,
    pub props: Vec<PropOut>,
    pub corpses: Vec<CorpseOut>,
    pub locker: Option<LockerOut>,
    pub rats: Vec<RatSpot>,
    pub counts: Vec<i32>,
    /// Entities the randomizer switched on or off (for checking against a save).
    pub active: Vec<(String, bool)>,
}

#[derive(Clone, Debug, Default)]
pub struct Spoiler {
    pub seed: i32,
    pub new_game_plus: bool,
    pub codes: Vec<CodeOut>,
    pub lockers: Vec<LockerOut>,
    pub hub_lockers: Vec<String>,
    pub fuses_needed: i32,
    pub fuse_boxes_powered: Vec<String>,
    pub comms_key: Option<(String, String, String)>, // map, entity, author (whose note points to it)
    pub maps: Vec<MapResult>,
    pub item_seeds: Vec<(String, i32)>,
    pub prop_seeds: Vec<(String, i32)>,
    pub warnings: Vec<String>,
}

impl Spoiler {
    pub fn map(&self, name: &str) -> Option<&MapResult> {
        self.maps.iter().find(|m| m.name == name)
    }
}

// ----------------------------------------------------------------------------------------------
// Setup state (what SetupRandomization leaves behind)

#[derive(Clone, Debug)]
struct ItemMap {
    name: String,
    seed: i32,
    total: [i32; NT],
    min: [i32; NT],
    max: [i32; NT],
    cnt: [i32; NT],
    lim_exists: [bool; NT],
    max_lim: [i32; NT],
}

#[derive(Clone, Debug)]
struct TrapMap {
    name: String,
    seed: i32,
    count: i32,
    weights: [f32; 3],
}

#[derive(Clone, Debug)]
struct Corpse {
    map: usize,
    name: String,
    rat_feed: String,
    dogtag_ent: String,
    prio: bool,
    active: bool,
    dogtag_file: String,
}

#[derive(Clone, Debug)]
struct PropMap {
    name: String,
    seed: i32,
    counts: [i32; 3], // ExplosiveBarrel, Brick, GasCanister (the randomizer's enum order)
}

#[derive(Clone, Debug)]
struct Locker {
    name: String,
    level: String,
    pos_index: i32,
}

fn round_to_int(x: f32) -> i32 {
    (x + 0.5).floor() as i32
}

pub fn generate(gd: &GameData, st: &Settings, seed: i32) -> Spoiler {
    let cfg = &gd.cfg;
    let ngp = st.new_game_plus;
    let mut warnings = vec![];

    // ---- Init(): the default trap data, seeded with the "init" stage
    let mut rng = Rng::new(stage_seed(seed, "init"));
    let default_trap = TrapMap { name: "default".into(), seed: rng.rand_l(0, 2_000_000_000), count: -1, weights: [1.0; 3] };

    // ---- SetupRandomization(), seeded with the "setup" stage
    rng.srand(stage_seed(seed, "setup"));

    // SetupRandomization_Items
    let res_mul = st.f(cfg, S_RESOURCES);
    let ammo_mul = st.f(cfg, S_AMMO);
    let is_ammo = |t: usize| t == 2 || t == 3;
    let mut imaps: Vec<ItemMap> = vec![];
    for m in &cfg.item_maps {
        let mut im = ItemMap {
            name: m.name.clone(),
            seed: rng.rand_l(0, 2_000_000_000),
            total: [0; NT],
            min: [0; NT],
            max: [0; NT],
            cnt: [0; NT],
            lim_exists: [false; NT],
            max_lim: [0; NT],
        };
        for (t, tc) in m.types.iter().enumerate() {
            if !tc.present {
                continue;
            }
            im.total[t] = tc.total;
            im.min[t] = tc.min;
            im.max[t] = tc.max;
            im.lim_exists[t] = tc.limited;
            let mul = if is_ammo(t) { ammo_mul } else { res_mul };
            if tc.allow_multiply && mul > 1.0 {
                im.max[t] = round_to_int(im.max[t] as f32 * mul).min(im.total[t]);
            }
        }
        im.cnt = im.max;
        imaps.push(im);
    }

    let mut target = [0i32; NT];
    let mut max_limited = [0i32; NT];
    let mut limited_count = [0i32; NT];
    let fuses_needed = if st.b(cfg, S_FUSES) { 4 - st.i(cfg, S_POWERED_BOXES) } else { 0 };
    for dc in &cfg.default_counts {
        let t = dc.ty;
        let mut base = dc.target;
        if st.b(cfg, S_HARDCORE_HEALTH) {
            if t == T_BANDAGE {
                base = round_to_int(base as f32 * 0.7);
            } else if t == T_MEDKIT {
                base = round_to_int(base as f32 * 1.5);
            }
        }
        let mul = if is_ammo(t) { ammo_mul } else { res_mul };
        target[t] = round_to_int(base as f32 * if dc.allow_multiply { mul } else { 1.0 });

        if t == T_FUSE {
            if fuses_needed > 0 {
                let extra = (st.sel(S_RESOURCES) + 1).clamp(0, 8);
                target[t] = fuses_needed + extra;
            } else {
                target[t] = 0;
            }
            max_limited[t] = target[t] - fuses_needed;
            let mut max_fuses: i32 = imaps.iter().map(|m| m.max[t]).sum();
            while max_fuses < target[t] {
                let mut found = false;
                for m in imaps.iter_mut() {
                    if matches!(m.name.as_str(), "maintenance" | "soldier_quarters" | "arsenal" | "prison") {
                        found = true;
                        max_fuses += 1;
                        m.max[t] += 1;
                        m.cnt[t] += 1;
                    }
                }
                if !found {
                    break;
                }
            }
        }
        if t == T_POCKETBAG {
            // Item_GetMaxSlotsCount() (15) - default slots - 2 pocket bags that aren't randomized
            let remaining = 15 - st.f(cfg, S_INVENTORY) as i32 - 2;
            target[t] = target[t].min(remaining);
        }
    }

    for t in 0..NT {
        let mut tokens: Vec<usize> = vec![];
        let mut total_min = 0;
        for (i, m) in imaps.iter().enumerate() {
            for _ in 0..m.max[t].max(0) {
                tokens.push(i);
            }
            total_min += m.min[t];
        }
        if target[t] < total_min {
            target[t] = total_min;
        }
        let mut guard = 0u32;
        while tokens.len() as i32 > target[t] {
            let idx = rng.rand_l(0, tokens.len() as i32 - 1) as usize;
            let mi = tokens[idx];
            guard += 1;
            if guard > 5_000_000 {
                warnings.push(format!("{}: the game would never finish removing these (it would hang)", ITEM_TYPES[t]));
                break;
            }
            if imaps[mi].cnt[t] == imaps[mi].min[t] {
                continue;
            }
            tokens.remove(idx);
            imaps[mi].cnt[t] -= 1;
        }
        if max_limited[t] > 0 {
            let ids: Vec<usize> = (0..imaps.len()).filter(|&i| imaps[i].lim_exists[t] && imaps[i].cnt[t] > 0).collect();
            let mut k = rng.rand_l(0, ids.len() as i32 - 1);
            if ids.is_empty() {
                warnings.push("No map can hold the limited fuses (the game would crash here)".into());
            }
            while !ids.is_empty() && limited_count[t] < max_limited[t] {
                let id = ids[k as usize];
                k = (k + 1) % ids.len() as i32;
                imaps[id].max_lim[t] += 1;
                limited_count[t] += 1;
            }
        }
    }

    // SetupRandomization_Traps
    let trap_level = st.i(cfg, S_TRAPS);
    let mut tmaps: Vec<TrapMap> = vec![default_trap.clone()];
    for m in &cfg.trap_maps {
        let seed_m = rng.rand_l(0, 2_000_000_000);
        let mut count = -1;
        for (lvl, traps) in &m.levels {
            if *lvl != trap_level {
                continue;
            }
            count = traps.unwrap_or(default_trap.count);
            break;
        }
        if count == -1 {
            count = default_trap.count;
        }
        if m.name == "officer_hub" && !ngp {
            count = 0;
        }
        let weights = [m.weights[0].unwrap_or(1.0), m.weights[1].unwrap_or(1.0), m.weights[2].unwrap_or(1.0)];
        tmaps.push(TrapMap { name: m.name.clone(), seed: seed_m, count, weights });
    }

    // SetupRandomization_Codes
    let codes: Vec<CodeOut> = cfg
        .codes
        .iter()
        .map(|c| CodeOut { name: c.name.clone(), lock: c.lock.clone(), dogtag_file: c.dogtag.clone(), code: rng.rand_l(0, 9999) })
        .collect();

    // SetupRandomization_DogtagsAndCorpses
    let mut corpse_count = st.i(cfg, S_RAT_CORPSES);
    let mut corpses: Vec<Corpse> = vec![];
    let mut map_cur: Vec<i32> = vec![];
    let mut map_max: Vec<i32> = vec![];
    let mut inactive_ids: Vec<usize> = vec![];
    let mut dog_corpses: Vec<usize> = vec![];
    for (mi, m) in cfg.corpse_maps.iter().enumerate() {
        map_cur.push(0);
        for c in &m.corpses {
            let id = corpses.len();
            let active = ((!ngp) && c.active_first) || c.rat_feed.is_empty() || c.force_active;
            corpses.push(Corpse {
                map: mi,
                name: c.name.clone(),
                rat_feed: c.rat_feed.clone(),
                dogtag_ent: c.dogtag.clone(),
                prio: c.prioritize,
                active,
                dogtag_file: if ngp { String::new() } else { c.dogtag_file_first.clone() },
            });
            if active {
                corpse_count -= 1;
                map_cur[mi] += 1;
                if !c.dogtag.is_empty() {
                    dog_corpses.push(id);
                }
            } else {
                inactive_ids.push(id);
            }
        }
        map_max.push(m.max_corpses.unwrap_or(m.corpses.len() as i32));
    }
    if ngp {
        let mut n = 0;
        while n < corpse_count && !inactive_ids.is_empty() {
            let i = rng.rand_l(0, inactive_ids.len() as i32 - 1) as usize;
            let cid = inactive_ids[i];
            let mi = corpses[cid].map;
            if map_cur[mi] < map_max[mi] {
                corpses[cid].active = true;
                map_cur[mi] += 1;
                dog_corpses.push(cid);
                n += 1;
            }
            inactive_ids.remove(i);
        }
    }
    // sortDesc() on handles with opCmp: AngelScript's insertion sort (stable), prioritized first.
    let mut sorted: Vec<usize> = dog_corpses.iter().copied().filter(|&c| corpses[c].prio).collect();
    sorted.extend(dog_corpses.iter().copied().filter(|&c| !corpses[c].prio));
    let dog_corpses = sorted;

    let mut tags: Vec<&str> = vec![
        "dogtag_auclair_3397_withstring.ent",
        "dogtag_bardin_1889_withstring.ent",
        "dogtag_boucher_1923_withstring.ent",
        "dogtag_fortin_7750_withstring.ent",
        "dogtag_travers_8583_withstring.ent",
    ];
    if ngp {
        tags.push("dogtag_laval_0269_withstring.ent");
        tags.push("dogtag_giraud_1734_withstring.ent");
    }
    let mut first_dud = tags.len();
    if st.b(cfg, S_FUEL_LOCK) {
        tags.push("dogtag_millard_withcode_withstring.ent");
        first_dud = tags.len();
    } else {
        tags.push("dogtag_millard_withstring.ent");
    }
    const DUDS: [&str; 13] = [
        "dogtag_courcy_withstring.ent", "dogtag_granat_withstring.ent", "dogtag_breon_withstring.ent",
        "dogtag_brillant_withstring.ent", "dogtag_noury_withstring.ent", "dogtag_dehay_withstring.ent",
        "dogtag_garrard_withstring.ent", "dogtag_lebert_withstring.ent", "dogtag_conard_withstring.ent",
        "dogtag_dosier_withstring.ent", "dogtag_choppin_withstring.ent", "dogtag_alphonse_withstring.ent",
        "dogtag_batiste_withstring.ent",
    ];
    for d in DUDS {
        if tags.len() >= dog_corpses.len() {
            break;
        }
        tags.push(d);
    }
    const NO_FUEL_CODE: [&str; 5] = ["Cell", "Storage_Old", "Storage_Start", "Storage_Mid", "Storage_End"];
    let mut distributed = false;
    for _attempt in 0..=101 {
        // DogtagsAndCorpses_DistributeDogtags
        let mut remaining: Vec<usize> = (0..tags.len()).collect();
        let mut selected: Vec<String> = vec![];
        let mut failed = false;
        for &cid in &dog_corpses {
            let c = &corpses[cid];
            if !c.dogtag_file.is_empty() {
                selected.push(c.dogtag_file.clone());
                continue;
            }
            if remaining.is_empty() {
                selected.push(String::new());
                continue;
            }
            let allow_fuel = !NO_FUEL_CODE.contains(&c.name.as_str());
            let k = loop {
                let (k, last) = if c.prio && remaining[0] < first_dud {
                    let mut last_non_dud = 0usize;
                    while last_non_dud != remaining.len() && remaining[last_non_dud] < first_dud {
                        last_non_dud += 1;
                    }
                    let last_non_dud = last_non_dud as i32 - 1;
                    (rng.rand_l(0, last_non_dud) as usize, last_non_dud == 0)
                } else {
                    (rng.rand_l(0, remaining.len() as i32 - 1) as usize, remaining.len() == 1)
                };
                if allow_fuel || tags[remaining[k]] != "dogtag_millard_withcode_withstring.ent" {
                    break Some(k);
                }
                if last {
                    break None;
                }
            };
            let Some(k) = k else {
                failed = true;
                break;
            };
            selected.push(tags[remaining[k]].to_string());
            remaining.remove(k);
        }
        if !failed && selected.len() == dog_corpses.len() {
            for (cid, f) in dog_corpses.iter().zip(selected) {
                corpses[*cid].dogtag_file = f;
            }
            distributed = true;
            break;
        }
    }
    if !distributed {
        warnings.push("The game couldn't find a valid dog tag distribution for this seed".into());
    }

    // SetupRandomization_Props
    let mut pmaps: Vec<PropMap> = vec![];
    for m in &cfg.prop_maps {
        let seed_m = rng.rand_l(0, 2_000_000_000);
        pmaps.push(PropMap { name: m.name.clone(), seed: seed_m, counts: prop_counts(m) });
    }

    // SetupRandomization_Lockers
    let mut lockers: Vec<Locker> = vec![];
    if st.b(cfg, S_RANDOM_LOCKERS) {
        let mut names = vec!["Travers", "Auclair", "Laval", "Giraud", "Boucher", "Fortin", "Bardin"];
        for level in ["arsenal", "maintenance", "prison", "soldier_quarters"] {
            let k = rng.rand_l(0, names.len() as i32 - 1) as usize;
            let pos_index = rng.rand_l(0, 100_000);
            lockers.push(Locker { name: names[k].to_string(), level: level.to_string(), pos_index });
            names.remove(k);
        }
    }
    let hub_lockers: Vec<String> = ["Travers", "Auclair", "Laval", "Giraud", "Boucher", "Fortin", "Bardin"]
        .iter()
        .filter(|n| !lockers.iter().any(|l| l.name == **n))
        .map(|s| s.to_string())
        .collect();

    // ---- GeneratorModule: which fuse boxes start powered ("fuseboxes" stage)
    let mut fuse_boxes_powered = vec![];
    if st.b(cfg, S_FUSES) {
        let mut r = Rng::new(stage_seed(seed, "fuseboxes"));
        let mut maps = vec!["maintenance", "soldier_quarters", "arsenal", "prison"];
        for _ in 0..st.i(cfg, S_POWERED_BOXES) {
            if maps.is_empty() {
                break;
            }
            let id = r.rand_l(0, maps.len() as i32 - 1) as usize;
            fuse_boxes_powered.push(maps.remove(id).to_string());
        }
    }

    // ---- Per map: what OnMapEnter does on the first visit
    let code_for_tag = |file: &str| codes.iter().find(|c| !c.dogtag_file.is_empty() && c.dogtag_file == file);
    let mut maps_out = vec![];
    let mut comms_key = None;
    for md in &gd.maps {
        let mut mr = MapResult { name: md.name.clone(), counts: vec![0; NT], ..Default::default() };
        let mut active: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        // The engine's GetEntityArray only returns active entities: the ones placed active in the
        // editor and not switched off by the map script's OnStart (which runs first).
        let script_off = map_script_disabled(&md.name, st, gd);
        let present = |e: &Entity| e.editor_active && !script_off.iter().any(|p| matches_pattern(p, &e.name));

        // OnMapEnter_Items
        if let Some(im) = imaps.iter().find(|m| m.name == md.name) {
            mr.counts = im.cnt.to_vec();
            let mut sorted_items: Vec<Vec<usize>> = vec![vec![]; NT];
            for (i, e) in md.entities.iter().enumerate() {
                if e.kind != EntKind::Pickup || e.exclude_from_randomization || !present(e) {
                    continue;
                }
                if let Some(t) = item_type_index(&e.item_type) {
                    sorted_items[t].push(i);
                }
            }
            for t in 0..NT {
                if sorted_items[t].len() as i32 != im.total[t] && !(im.total[t] == 0 && sorted_items[t].is_empty()) {
                    warnings.push(format!(
                        "{}: {} spots for {} in the map, the config says {}",
                        map_display_name(&md.name),
                        sorted_items[t].len(),
                        ITEM_TYPES[t],
                        im.total[t]
                    ));
                }
            }
            let mut r = Rng::new(im.seed);
            let mut inactive: std::collections::HashSet<usize> = Default::default();
            let limited = |i: usize| md.entities[i].user_var == "Limited";
            for t in 0..NT {
                let target = im.cnt[t];
                let list = &mut sorted_items[t];
                let (mut lim, mut nonlim, mut ilim, mut inonlim) = (vec![], vec![], vec![], vec![]);
                while list.len() as i32 > target {
                    let i = r.rand_l(0, list.len() as i32 - 1) as usize;
                    let e = list.remove(i);
                    inactive.insert(e);
                    let rep_prefix = format!("{}_Replacement_", md.entities[e].name);
                    for x in md.entities.iter().filter(|x| x.name.starts_with(&rep_prefix)) {
                        active.insert(x.name.clone(), true);
                    }
                    if limited(e) { ilim.push(e) } else { inonlim.push(e) }
                }
                for &e in list.iter() {
                    if limited(e) { lim.push(e) } else { nonlim.push(e) }
                }
                let mut swap = |act: &mut Vec<usize>, deact: &mut Vec<usize>, r: &mut Rng, inactive: &mut std::collections::HashSet<usize>| {
                    if act.is_empty() || deact.is_empty() {
                        return false;
                    }
                    let a = r.rand_l(0, act.len() as i32 - 1) as usize;
                    let b = r.rand_l(0, deact.len() as i32 - 1) as usize;
                    inactive.remove(&act[a]);
                    inactive.insert(deact[b]);
                    act.remove(a);
                    deact.remove(b);
                    true
                };
                let mut n_lim = lim.len() as i32;
                let max_lim = im.max_lim[t];
                if t == T_FUSE && (md.name == "arsenal" || md.name == "prison") {
                    let mut i = 0usize;
                    while i < nonlim.len() {
                        if nonlim.len() < 2 && r.rand_l(0, 3) == 0 {
                            i += 1;
                            continue;
                        }
                        if n_lim >= max_lim {
                            break;
                        }
                        if swap(&mut ilim, &mut nonlim, &mut r, &mut inactive) {
                            n_lim += 1;
                        } else {
                            break;
                        }
                        i += 1;
                    }
                }
                while n_lim > max_lim {
                    if swap(&mut inonlim, &mut lim, &mut r, &mut inactive) {
                        n_lim -= 1;
                    } else {
                        break;
                    }
                }
            }
            let mut on: Vec<usize> = vec![];
            for t in 0..NT {
                // every candidate of this type, in file order
                for (i, e) in md.entities.iter().enumerate() {
                    if e.kind != EntKind::Pickup || e.exclude_from_randomization || !present(e) || item_type_index(&e.item_type) != Some(t) {
                        continue;
                    }
                    let is_on = !inactive.contains(&i);
                    active.insert(e.name.clone(), is_on);
                    if is_on {
                        on.push(i);
                    } else {
                        mr.empty_slots.push(EmptySlot { ty: t, entity: e.name.clone(), pos: e.pos });
                    }
                }
            }
            for i in on {
                let e = &md.entities[i];
                let t = item_type_index(&e.item_type).unwrap();
                let note = if e.user_var == "FallPatch" { "added in the Fall patch".to_string() } else { String::new() };
                mr.items.push(PlacedItem { ty: t, entity: e.name.clone(), pos: e.pos, room: md.room_of(e.pos), note });
            }
        }

        // soldier_quarters.hps OnEnter: "Picart's Key 3 is too difficult to find, use one of the others."
        if md.name == "soldier_quarters" && active.get("CommunicationsKey_Picart_3") == Some(&true) {
            let n = Rng::new(stage_seed(seed, "sq_picart")).rand_l(1, 2);
            let new_name = format!("CommunicationsKey_Picart_{n}");
            active.insert("CommunicationsKey_Picart_3".into(), false);
            active.insert(new_name.clone(), true);
            if let Some(ix) = mr.items.iter().position(|i| i.entity == "CommunicationsKey_Picart_3") {
                let old = mr.items.remove(ix);
                mr.empty_slots.push(EmptySlot { ty: old.ty, entity: old.entity, pos: old.pos });
            }
            if let Some(e) = md.entity(&new_name) {
                mr.empty_slots.retain(|s| s.entity != new_name);
                mr.items.push(PlacedItem {
                    ty: T_COMMSKEY,
                    entity: new_name.clone(),
                    pos: e.pos,
                    room: md.room_of(e.pos),
                    note: "moved here from Picart's 3rd spot by the map script".into(),
                });
            }
        }
        for it in &mr.items {
            if it.ty == T_COMMSKEY {
                let author = it.entity.split('_').nth(1).unwrap_or("").to_string();
                comms_key = Some((md.name.clone(), it.entity.clone(), author));
            }
        }

        // OnMapEnter_Traps
        let tm = tmaps.iter().skip(1).find(|t| t.name == md.name).unwrap_or(&tmaps[0]);
        let mut traps: Vec<usize> = md.entities.iter().enumerate().filter(|(_, e)| e.kind == EntKind::Trap && present(e)).map(|(i, _)| i).collect();
        if !traps.is_empty() {
            let mut r = Rng::new(tm.seed);
            let mut kinds: std::collections::HashMap<usize, Option<usize>> = Default::default();
            let mut trap_active: std::collections::HashMap<usize, bool> = Default::default();
            let mut randomize_type = |i: usize, r: &mut Rng| {
                let e = &md.entities[i];
                let avail = |j: usize| e.trap_can[j] && !(e.trap_door && j == 1);
                let total: f32 = (0..3).filter(|&j| avail(j)).map(|j| tm.weights[j]).sum();
                let x = r.rand_f(0.0, total);
                let mut cum = 0.0f32;
                let mut chosen = None;
                for j in 0..3 {
                    if !avail(j) {
                        continue;
                    }
                    let w = tm.weights[j];
                    if x > w + cum {
                        cum += w;
                        continue;
                    }
                    chosen = Some(j);
                    break;
                }
                kinds.insert(i, chosen);
            };
            while tm.count >= 0 && traps.len() as i32 > tm.count {
                let ix = r.rand_l(0, traps.len() as i32 - 1) as usize;
                let t = traps[ix];
                if md.entities[t].trap_exclude {
                    randomize_type(t, &mut r);
                    trap_active.insert(t, md.entities[t].editor_active);
                    traps.remove(ix);
                    continue;
                }
                trap_active.insert(t, false);
                traps.remove(ix);
            }
            for &t in &traps {
                trap_active.insert(t, true);
                randomize_type(t, &mut r);
            }
            for (i, e) in md.entities.iter().enumerate() {
                if e.kind != EntKind::Trap {
                    continue;
                }
                let on = trap_active.get(&i).copied().unwrap_or(present(e));
                active.insert(e.name.clone(), on);
                if on {
                    mr.traps.push(TrapOut { entity: e.name.clone(), pos: e.pos, room: md.room_of(e.pos), kind: kinds.get(&i).copied().flatten() });
                }
            }
        }

        // OnMapEnter_DogtagsAndCorpses
        if let Some(mi) = cfg.corpse_maps.iter().position(|m| m.name == md.name) {
            for c in corpses.iter().filter(|c| c.map == mi) {
                if !c.rat_feed.is_empty() {
                    active.insert(c.rat_feed.clone(), c.active);
                }
                if !c.active {
                    continue;
                }
                let pos = md.position_of(&c.dogtag_ent).or_else(|| md.position_of(&c.rat_feed));
                let code = code_for_tag(&c.dogtag_file).map(|cd| (cd.name.clone(), cd.code));
                mr.corpses.push(CorpseOut {
                    name: c.name.clone(),
                    dogtag_file: c.dogtag_file.clone(),
                    dogtag: dogtag_label(&c.dogtag_file),
                    code,
                    pos,
                    room: pos.map(|p| md.room_of(p)).unwrap_or_else(|| "—".into()),
                });
            }
        }

        // OnMapEnter_Props
        if let Some(pm) = pmaps.iter().find(|p| p.name == md.name) {
            for e in md.entities.iter().filter(|e| e.user_var == "DoNotRandomize" && present(e)) {
                if let Some(ty) = prop_kind(e.kind) {
                    mr.props.push(PropOut { kind: ty, fixed: true, entity: e.name.clone(), pos: e.pos, room: md.room_of(e.pos) });
                }
            }
            let mut r = Rng::new(pm.seed);
            for ty in 0..3 {
                // GetEntityArray by script class (bricks are cScrPropHeavyThrowable), in the map's
                // order, inactive ones included: the candidates are placed inactive in the editor.
                let mut pool: Vec<&Entity> = md.entities.iter().filter(|e| prop_kind(e.kind) == Some(ty) && e.user_var != "DoNotRandomize").collect();
                for _ in 0..pm.counts[ty] {
                    if pool.is_empty() {
                        warnings.push(format!("{}: not enough {} spots", map_display_name(&md.name), PROP_TYPES[ty]));
                        break;
                    }
                    let e = pool.remove(r.rand_l(0, pool.len() as i32 - 1) as usize);
                    active.insert(e.name.clone(), true);
                    mr.props.push(PropOut { kind: ty, fixed: false, entity: e.name.clone(), pos: e.pos, room: md.room_of(e.pos) });
                }
            }
        }

        // OnMapEnter_Lockers
        if let Some(l) = lockers.iter().find(|l| l.level == md.name) {
            let count = md.areas.iter().filter(|a| a.name.starts_with("LockerPos_")).count() as i32;
            let n = if count > 0 { l.pos_index % count + 1 } else { 0 };
            let area = format!("LockerPos_{n}");
            let pos = md.area(&area).map(|a| a.pos);
            mr.locker = Some(LockerOut {
                name: l.name.clone(),
                level: l.level.clone(),
                position_index: l.pos_index,
                area,
                pos,
                room: pos.map(|p| md.room_of(p)).unwrap_or_else(|| "—".into()),
                code: codes.iter().find(|c| c.name == l.name).map(|c| c.code),
            });
        }

        // Rat map: feeding spots (on or off as the corpses came out) and rat holes
        let corpse_map = cfg.corpse_maps.iter().position(|m| m.name == md.name);
        for a in &md.areas {
            let hole = a.kind == "GhoulHole" && a.name.starts_with("RatHole");
            if a.kind != "RatFeed" && !hole {
                continue;
            }
            let corpse = corpse_map.and_then(|mi| corpses.iter().find(|c| c.map == mi && c.rat_feed == a.name)).map(|c| c.name.clone());
            mr.rats.push(RatSpot {
                area: a.name.clone(),
                pos: a.pos,
                room: md.room_of(a.pos),
                hole,
                active: hole || active.get(&a.name).copied().unwrap_or(a.active),
                corpse,
            });
        }

        let mut act: Vec<(String, bool)> = active.into_iter().collect();
        act.sort();
        mr.active = act;
        maps_out.push(mr);
    }

    Spoiler {
        seed,
        new_game_plus: ngp,
        lockers: maps_out.iter().filter_map(|m| m.locker.clone()).collect(),
        codes,
        hub_lockers,
        fuses_needed,
        fuse_boxes_powered,
        comms_key,
        item_seeds: imaps.iter().map(|m| (m.name.clone(), m.seed)).collect(),
        prop_seeds: pmaps.iter().map(|m| (m.name.clone(), m.seed)).collect(),
        maps: maps_out,
        warnings,
    }
}

/// "dogtag_travers_8583_withstring.ent" -> "Travers"
pub fn dogtag_label(file: &str) -> String {
    if file.is_empty() {
        return "—".into();
    }
    let core = file.trim_end_matches(".ent").trim_start_matches("dogtag_");
    let name = core.split('_').next().unwrap_or(core);
    let mut c = name.chars();
    let pretty = match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    };
    if file.contains("millard_withcode") { format!("{pretty} (fuel storage code)") } else { pretty }
}

/// Entities a map script's OnStart switches off before the randomizer looks at the map.
fn map_script_disabled(map: &str, st: &Settings, gd: &GameData) -> Vec<String> {
    let mut v = vec![];
    if map == "officer_hub" {
        if st.new_game_plus {
            for p in ["Trap_16", "Trap_16*", "Trap_12", "Trap_12*"] {
                v.push(p.to_string());
            }
        }
        // "Disable pocket bags if the default slot count is too high"
        if 15 - (st.f(&gd.cfg, S_INVENTORY) as i32) < 2 {
            v.push("pocket_bag_pickup_2".into());
        }
    }
    v
}

fn prop_kind(k: EntKind) -> Option<usize> {
    match k {
        EntKind::ExplosiveBarrel => Some(0),
        EntKind::HeavyThrowable => Some(1),
        EntKind::GasCanister => Some(2),
        _ => None,
    }
}

/// A map's counts from prop_randomization.cfg, in the randomizer's enum order.
fn prop_counts(m: &PropMapCfg) -> [i32; 3] {
    let mut counts = [0; 3];
    for (n, c) in &m.counts {
        match n.as_str() {
            "ExplosiveBarrel" => counts[0] = *c,
            "Brick" => counts[1] = *c,
            "GasCanister" => counts[2] = *c,
            _ => {}
        }
    }
    counts
}

/// The engine's name patterns: a trailing '*' matches any ending.
fn matches_pattern(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

