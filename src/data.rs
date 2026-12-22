//! Reads what the randomizer reads from the game folder: its config files, the maps' entity and
//! area files, and the entity definitions (.ent) they refer to.

use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The maps the randomizer knows, in the order a run visits them.
pub const MAPS: [&str; 7] = ["officer_hub", "arsenal", "tunnels", "maintenance", "prison", "soldier_quarters", "arena"];

pub fn map_display_name(map: &str) -> &'static str {
    match map {
        "officer_hub" => "Officer Hub",
        "arsenal" => "Arsenal",
        "tunnels" => "Tunnels",
        "maintenance" => "Maintenance",
        "prison" => "Prison",
        "soldier_quarters" => "Soldier Quarters",
        "arena" => "Arena",
        _ => "?",
    }
}

// ----------------------------------------------------------------------------------------------
// Small XML helpers (attributes read the way the engine's GetAttribute* calls read them)

fn attr<'a>(n: &roxmltree::Node<'a, '_>, k: &str) -> &'a str {
    n.attribute(k).unwrap_or("")
}
fn attr_i32(n: &roxmltree::Node, k: &str, d: i32) -> i32 {
    n.attribute(k).and_then(|v| v.trim().parse::<f64>().ok()).map(|v| v as i32).unwrap_or(d)
}
fn attr_f32(n: &roxmltree::Node, k: &str, d: f32) -> f32 {
    n.attribute(k).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(d)
}
fn attr_bool(n: &roxmltree::Node, k: &str, d: bool) -> bool {
    match n.attribute(k) {
        Some(v) => v.trim().eq_ignore_ascii_case("true") || v.trim() == "1",
        None => d,
    }
}
fn elems<'a, 'i>(n: roxmltree::Node<'a, 'i>, tag: &'static str) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    n.children().filter(move |c| c.is_element() && c.has_tag_name(tag))
}
fn first<'a, 'i>(n: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.has_tag_name(tag))
}
fn read_text(p: &Path) -> Result<String> {
    let b = fs::read(p).with_context(|| format!("reading {}", p.display()))?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}
fn parse_vec3(s: &str) -> [f32; 3] {
    let mut v = [0f32; 3];
    for (i, p) in s.split_whitespace().take(3).enumerate() {
        v[i] = p.parse().unwrap_or(0.0);
    }
    v
}

// ----------------------------------------------------------------------------------------------
// Config files

/// Randomized item types, in the randomizer's enum order (the order matters: it is the order of draws).
pub const ITEM_TYPES: [&str; 15] = [
    "Bandage", "Medkit", "Ammunition", "ShotgunAmmunition", "EmptyBottle", "Flare", "Grenade", "GasGrenade",
    "Fuel", "ClothPiece", "Stick", "PocketBag", "CommunicationsKey", "Fuse", "Meat",
];
pub const NT: usize = ITEM_TYPES.len();
pub const T_BANDAGE: usize = 0;
pub const T_MEDKIT: usize = 1;
pub const T_POCKETBAG: usize = 11;
pub const T_COMMSKEY: usize = 12;
pub const T_FUSE: usize = 13;

pub fn item_type_index(s: &str) -> Option<usize> {
    ITEM_TYPES.iter().position(|t| *t == s)
}

pub fn item_display_name(t: usize) -> &'static str {
    [
        "Bandage", "Medkit", "Pistol Ammo", "Shotgun Shells", "Empty Bottle", "Flare", "Grenade", "Gas Grenade",
        "Fuel", "Cloth", "Stick", "Pocket Bag", "Communications Key", "Fuse", "Meat",
    ][t]
}

#[derive(Clone, Debug, Default)]
pub struct ItemTypeCfg {
    pub total: i32,
    pub min: i32,
    pub max: i32,
    pub limited: bool,
    pub allow_multiply: bool,
    pub present: bool,
}

#[derive(Clone, Debug)]
pub struct ItemMapCfg {
    pub name: String,
    pub types: Vec<ItemTypeCfg>, // NT entries, in the order listed in the file (draws don't depend on it)
}

#[derive(Clone, Debug)]
pub struct DefaultCountCfg {
    pub ty: usize,
    pub name: String,
    pub target: i32,
    pub allow_multiply: bool,
}

#[derive(Clone, Debug)]
pub struct TrapMapCfg {
    pub name: String,
    pub levels: Vec<(i32, Option<i32>)>, // (Level, Traps)
    pub weights: [Option<f32>; 3],       // grenade, gas, fire
}

#[derive(Clone, Debug)]
pub struct CodeCfg {
    pub name: String,
    pub lock: String,
    pub dogtag: String,
}

#[derive(Clone, Debug)]
pub struct CorpseCfg {
    pub name: String,
    pub rat_feed: String,
    pub dogtag: String,
    pub prioritize: bool,
    pub active_first: bool,
    pub force_active: bool,
    pub dogtag_file_first: String,
    pub base_dogtag_file: String,
}

#[derive(Clone, Debug)]
pub struct CorpseMapCfg {
    pub name: String,
    pub max_corpses: Option<i32>,
    pub corpses: Vec<CorpseCfg>,
}

#[derive(Clone, Debug)]
pub struct PropMapCfg {
    pub name: String,
    pub counts: Vec<(String, i32)>,
}

#[derive(Clone, Debug)]
pub struct DiffValue {
    pub id: i32,
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct DiffEntry {
    pub id: i32,
    pub name: String,
    pub ty: String, // Bool, Int, Float
    pub values: Vec<DiffValue>,
    pub presets: [i32; 5], // VeryEasy, Easy, Normal, Hard, VeryHard
}

pub const PRESETS: [&str; 5] = ["Very Easy", "Easy", "Normal", "Hard", "Very Hard"];

#[derive(Clone, Debug)]
pub struct Configs {
    pub item_maps: Vec<ItemMapCfg>,
    pub default_counts: Vec<DefaultCountCfg>,
    pub trap_maps: Vec<TrapMapCfg>,
    pub codes: Vec<CodeCfg>,
    pub corpse_maps: Vec<CorpseMapCfg>,
    pub prop_maps: Vec<PropMapCfg>,
    pub difficulty: Vec<DiffEntry>,
}

fn load_configs(root: &Path) -> Result<Configs> {
    let cfg = |n: &str| root.join("config").join(n);

    // item_randomization.cfg
    let txt = read_text(&cfg("item_randomization.cfg"))?;
    let doc = roxmltree::Document::parse(&txt).context("item_randomization.cfg")?;
    let r = doc.root_element();
    let mut item_maps = vec![];
    if let Some(maps) = first(r, "Maps") {
        for m in maps.children().filter(|c| c.is_element()) {
            let mut types = vec![ItemTypeCfg::default(); NT];
            for it in m.children().filter(|c| c.is_element()) {
                let Some(t) = item_type_index(attr(&it, "Name")) else { continue };
                types[t] = ItemTypeCfg {
                    total: attr_i32(&it, "TotalSlots", 0),
                    min: attr_i32(&it, "Min", 0),
                    max: attr_i32(&it, "Max", 0),
                    limited: attr_bool(&it, "Limited", false),
                    allow_multiply: attr_bool(&it, "AllowMultiply", true),
                    present: true,
                };
            }
            item_maps.push(ItemMapCfg { name: attr(&m, "Name").to_string(), types });
        }
    }
    let mut default_counts = vec![];
    if let Some(dc) = first(r, "DefaultItemCount") {
        for it in dc.children().filter(|c| c.is_element()) {
            let name = attr(&it, "Name");
            let Some(t) = item_type_index(name) else { continue };
            default_counts.push(DefaultCountCfg {
                ty: t,
                name: name.to_string(),
                target: attr_i32(&it, "Target", 0),
                allow_multiply: attr_bool(&it, "AllowMultiply", true),
            });
        }
    }

    // traps.cfg
    let txt = read_text(&cfg("traps.cfg"))?;
    let doc = roxmltree::Document::parse(&txt).context("traps.cfg")?;
    let mut trap_maps = vec![];
    if let Some(maps) = first(doc.root_element(), "Maps") {
        for m in maps.children().filter(|c| c.is_element()) {
            let levels = m
                .children()
                .filter(|c| c.is_element())
                .map(|d| (attr_i32(&d, "Level", 0), d.attribute("Traps").and_then(|v| v.trim().parse().ok())))
                .collect();
            let w = |k: &str| m.attribute(k).and_then(|v| v.trim().parse::<f32>().ok());
            trap_maps.push(TrapMapCfg {
                name: attr(&m, "Name").to_string(),
                levels,
                weights: [w("GrenadeWeight"), w("GasWeight"), w("FireWeight")],
            });
        }
    }

    // code_randomization.cfg
    let txt = read_text(&cfg("code_randomization.cfg"))?;
    let doc = roxmltree::Document::parse(&txt).context("code_randomization.cfg")?;
    let codes = doc
        .root_element()
        .children()
        .filter(|c| c.is_element())
        .map(|c| CodeCfg {
            name: attr(&c, "Name").to_string(),
            lock: attr(&c, "Lock").to_string(),
            dogtag: attr(&c, "Dogtag").to_string(),
        })
        .collect();

    // corpse_randomization.cfg
    let txt = read_text(&cfg("corpse_randomization.cfg"))?;
    let doc = roxmltree::Document::parse(&txt).context("corpse_randomization.cfg")?;
    let corpse_maps = doc
        .root_element()
        .children()
        .filter(|c| c.is_element())
        .map(|m| CorpseMapCfg {
            name: attr(&m, "Name").to_string(),
            max_corpses: m.attribute("MaxCorpseCount").and_then(|v| v.trim().parse().ok()),
            corpses: m
                .children()
                .filter(|c| c.is_element())
                .map(|c| CorpseCfg {
                    name: attr(&c, "Name").to_string(),
                    rat_feed: attr(&c, "RatFeedEntity").to_string(),
                    dogtag: attr(&c, "Dogtag").to_string(),
                    prioritize: attr_bool(&c, "Prioritize", false),
                    active_first: attr_bool(&c, "ActiveFirstPlaythrough", false),
                    force_active: attr_bool(&c, "ForceActive", false),
                    dogtag_file_first: attr(&c, "DogtagFileFirstPlaythrough").to_string(),
                    base_dogtag_file: attr(&c, "BaseDogtagFile").to_string(),
                })
                .collect(),
        })
        .collect();

    // prop_randomization.cfg
    let txt = read_text(&cfg("prop_randomization.cfg"))?;
    let doc = roxmltree::Document::parse(&txt).context("prop_randomization.cfg")?;
    let mut prop_maps = vec![];
    if let Some(maps) = first(doc.root_element(), "Maps") {
        for m in maps.children().filter(|c| c.is_element()) {
            prop_maps.push(PropMapCfg {
                name: attr(&m, "Name").to_string(),
                counts: m
                    .children()
                    .filter(|c| c.is_element())
                    .map(|t| (attr(&t, "Name").to_string(), attr_i32(&t, "Count", 0)))
                    .collect(),
            });
        }
    }

    // difficulty_settings.cfg
    let txt = read_text(&cfg("difficulty_settings.cfg"))?;
    let doc = roxmltree::Document::parse(&txt).context("difficulty_settings.cfg")?;
    let mut difficulty = vec![];
    for e in doc.descendants().filter(|n| n.has_tag_name("Entry")) {
        let ty = attr(&e, "Type").to_string();
        let values = if ty == "Bool" {
            vec![
                DiffValue { id: 0, name: "Off".into(), value: "false".into() },
                DiffValue { id: 1, name: "On".into(), value: "true".into() },
            ]
        } else {
            first(e, "Values")
                .map(|vs| {
                    elems(vs, "Value")
                        .map(|v| DiffValue {
                            id: attr_i32(&v, "ID", -1),
                            name: attr(&v, "Name").trim_start_matches("CustomSettings_").to_string(),
                            value: attr(&v, "Value").to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let p = first(e, "PresetValueIDs");
        let pr = |k: &str| p.map(|p| attr_i32(&p, k, -1)).unwrap_or(-1);
        difficulty.push(DiffEntry {
            id: attr_i32(&e, "ID", -1),
            name: attr(&e, "Name").to_string(),
            ty,
            values,
            presets: [pr("VeryEasy"), pr("Easy"), pr("Normal"), pr("Hard"), pr("VeryHard")],
        });
    }

    Ok(Configs { item_maps, default_counts, trap_maps, codes, corpse_maps, prop_maps, difficulty })
}

// ----------------------------------------------------------------------------------------------
// Maps

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntKind {
    Pickup,
    Trap,
    ExplosiveBarrel,
    HeavyThrowable,
    GasCanister,
    Other,
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub name: String,
    pub pos: [f32; 3],
    pub kind: EntKind,
    pub file: String,
    /// Item type (instance override, else the .ent's), for pickups.
    pub item_type: String,
    /// The instance "UserVar" (the randomizer reads it as GetVarString("")).
    pub user_var: String,
    pub exclude_from_randomization: bool,
    pub trap_exclude: bool,
    pub trap_can: [bool; 3], // grenade, gas, fire
    pub trap_door: bool,
    /// Active as placed in the editor.
    pub editor_active: bool,
}

#[derive(Clone, Debug)]
pub struct Area {
    pub name: String,
    pub kind: String,
    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub scale: [f32; 3],
    /// Active as placed in the editor.
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct MapData {
    pub name: String,
    pub entities: Vec<Entity>,
    pub areas: Vec<Area>,
    pub ent_index: HashMap<String, usize>,
    pub area_index: HashMap<String, usize>,
    rooms: Vec<Room>,
    /// The walls, for drawing the map (empty if they couldn't be worked out).
    pub walls: Vec<crate::walls::WallSeg>,
    /// Why there are no walls, if there are none.
    pub walls_error: Option<String>,
}

#[derive(Clone, Debug)]
struct Room {
    label: String,
    priority: u8, // lower wins
    center: [f32; 3],
    half: [f32; 3],
    rot: [f32; 3],
    volume: f32,
}

#[derive(Default, Clone)]
struct EntDefs {
    by_file_name: HashMap<String, PathBuf>,
    cache: HashMap<String, (EntKind, String)>,
}

impl EntDefs {
    fn new(root: &Path) -> Self {
        let mut s = EntDefs::default();
        let mut stack = vec![root.join("entities"), root.join("mods").join("BunkerCoop").join("entities")];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                    if n.to_ascii_lowercase().ends_with(".ent") {
                        s.by_file_name.entry(n.to_ascii_lowercase()).or_insert(p);
                    }
                }
            }
        }
        s
    }

    /// The engine finds resources by file name, so do the same.
    fn info(&mut self, path: &str) -> (EntKind, String) {
        let key = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
        if let Some(v) = self.cache.get(&key) {
            return v.clone();
        }
        let mut out = (EntKind::Other, String::new());
        if let Some(p) = self.by_file_name.get(&key) {
            if let Ok(txt) = read_text(p) {
                if let Ok(doc) = roxmltree::Document::parse(&txt) {
                    if let Some(u) = doc.descendants().find(|n| n.has_tag_name("UserDefinedVariables")) {
                        out.0 = match attr(&u, "EntityType") {
                            "Prop_Pickup" => EntKind::Pickup,
                            "Prop_Trap" => EntKind::Trap,
                            "Prop_ExplosiveBarrel" => EntKind::ExplosiveBarrel,
                            "Prop_HeavyThrowable" => EntKind::HeavyThrowable,
                            "Prop_GasCanister" => EntKind::GasCanister,
                            _ => EntKind::Other,
                        };
                        // The randomizer goes by script class: bricks (concrete blocks) are Prop_Grab
                        // with CustomScriptClass cScrPropHeavyThrowable.
                        if let Some(v) = elems(u, "Var").find(|v| attr(v, "Name") == "CustomScriptClass") {
                            match attr(&v, "Value") {
                                "cScrPropHeavyThrowable" => out.0 = EntKind::HeavyThrowable,
                                "cScrPropExplosiveBarrel" => out.0 = EntKind::ExplosiveBarrel,
                                "cScrPropGasCanister" => out.0 = EntKind::GasCanister,
                                _ => {}
                            }
                        }
                        if let Some(v) = elems(u, "Var").find(|v| attr(v, "Name") == "ItemType") {
                            out.1 = attr(&v, "Value").to_string();
                        }
                    }
                }
            }
        }
        self.cache.insert(key, out.clone());
        out
    }
}

fn load_map(root: &Path, name: &str, defs: &mut EntDefs) -> Result<MapData> {
    let dir = root.join("maps").join(name);
    // Entities, section by section; each section has its own file index.
    let txt = read_text(&dir.join(format!("{name}.hpm_Entity")))?;
    let doc = roxmltree::Document::parse(&txt).with_context(|| format!("{name}.hpm_Entity"))?;
    let mut entities = vec![];
    for sec in doc.descendants().filter(|n| n.has_tag_name("Section")) {
        let mut files: HashMap<i32, &str> = HashMap::new();
        if let Some(fi) = first(sec, "FileIndex_Entities") {
            for f in elems(fi, "File") {
                files.insert(attr_i32(&f, "Id", -1), attr(&f, "Path"));
            }
        }
        for e in sec.descendants().filter(|n| n.has_tag_name("Entity")) {
            let file = files.get(&attr_i32(&e, "FileIndex", -1)).copied().unwrap_or("");
            let (kind, def_item_type) = defs.info(file);
            let mut vars: HashMap<&str, &str> = HashMap::new();
            if let Some(uv) = first(e, "UserVariables") {
                for v in elems(uv, "Var") {
                    vars.insert(attr(&v, "Name"), attr(&v, "Value"));
                }
            }
            let var = |k: &str| vars.get(k).copied().unwrap_or("");
            let var_bool = |k: &str, d: bool| match vars.get(k) {
                Some(v) => v.eq_ignore_ascii_case("true") || *v == "1",
                None => d,
            };
            let item_type = if !var("ItemType").is_empty() { var("ItemType").to_string() } else { def_item_type };
            entities.push(Entity {
                name: attr(&e, "Name").to_string(),
                pos: parse_vec3(attr(&e, "WorldPos")),
                kind,
                file: file.to_string(),
                item_type,
                user_var: var("UserVar").to_string(),
                exclude_from_randomization: var_bool("ExcludeFromRandomization", false),
                trap_exclude: var_bool("Trap_ExcludeFromRandomization", false),
                trap_can: [var_bool("Trap_CanBeGrenade", true), var_bool("Trap_CanBeGas", true), var_bool("Trap_CanBeFire", true)],
                trap_door: !var("Trap_DoorAttachPoint").is_empty(),
                editor_active: attr_bool(&e, "Active", true),
            });
        }
    }
    drop(doc);

    // Areas
    let mut areas = vec![];
    let ap = dir.join(format!("{name}.hpm_Area"));
    if ap.exists() {
        let txt = read_text(&ap)?;
        let doc = roxmltree::Document::parse(&txt).with_context(|| format!("{name}.hpm_Area"))?;
        for a in doc.descendants().filter(|n| n.has_tag_name("Area")) {
            areas.push(Area {
                name: attr(&a, "Name").to_string(),
                kind: attr(&a, "AreaType").to_string(),
                pos: parse_vec3(attr(&a, "WorldPos")),
                rot: parse_vec3(attr(&a, "Rotation")),
                scale: parse_vec3(attr(&a, "Scale")),
                active: attr_bool(&a, "Active", true),
            });
        }
    }

    let ent_index = entities.iter().enumerate().map(|(i, e)| (e.name.clone(), i)).collect();
    let area_index = areas.iter().enumerate().map(|(i, a)| (a.name.clone(), i)).collect();
    let rooms = build_rooms(&areas);
    Ok(MapData { name: name.to_string(), entities, areas, ent_index, area_index, rooms, walls: vec![], walls_error: None })
}

/// "VisibilityArea_officerLounge_2" -> "Officer Lounge"
pub fn pretty_room(raw: &str) -> String {
    let mut s = raw;
    for p in ["VisibilityArea_", "SoundOcclusion_", "SoundOcculsion_", "Soundscape_On_", "Soundscape_Off_", "SoundScape_On_", "SoundScape_Off_", "Soundscape_"] {
        if let Some(r) = s.strip_prefix(p) {
            s = r;
            break;
        }
    }
    // drop a trailing _<number>
    if let Some((head, tail)) = s.rsplit_once('_') {
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            s = head;
        }
    }
    let s = s.trim_end_matches(|c: char| c.is_ascii_digit());
    let mut words: Vec<String> = vec![];
    for part in s.split('_').filter(|p| !p.is_empty()) {
        let mut cur = String::new();
        let chars: Vec<char> = part.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            if i > 0 && c.is_uppercase() && (chars[i - 1].is_lowercase() || chars.get(i + 1).is_some_and(|n| n.is_lowercase())) {
                words.push(std::mem::take(&mut cur));
            }
            cur.push(c);
        }
        words.push(cur);
    }
    words
        .iter()
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_rooms(areas: &[Area]) -> Vec<Room> {
    let mut rooms = vec![];
    for a in areas {
        let priority = match a.kind.as_str() {
            "VisibilityArea" if a.name != "VisibilityArea" => 0,
            "SoundOcclusion" => 1,
            "Soundscape" if !a.name.contains("EXT") => 2,
            _ => continue,
        };
        let label = pretty_room(&a.name);
        if label.is_empty() {
            continue;
        }
        let half = [a.scale[0].abs() / 2.0, a.scale[1].abs() / 2.0, a.scale[2].abs() / 2.0];
        rooms.push(Room { label, priority, center: a.pos, half, rot: a.rot, volume: half[0] * half[1] * half[2] * 8.0 });
    }
    rooms
}

fn rotate_inverse(p: [f32; 3], rot: [f32; 3]) -> [f32; 3] {
    // World = Rz * Ry * Rx * local; local = Rx^T * Ry^T * Rz^T * world.
    let (sx, cx) = rot[0].sin_cos();
    let (sy, cy) = rot[1].sin_cos();
    let (sz, cz) = rot[2].sin_cos();
    let [x, y, z] = p;
    // Rz^T
    let (x, y) = (cz * x + sz * y, -sz * x + cz * y);
    // Ry^T
    let (x, z) = (cy * x - sy * z, sy * x + cy * z);
    // Rx^T
    let (y, z) = (cx * y + sx * z, -sx * y + cx * z);
    [x, y, z]
}

impl MapData {
    /// The room a position is in, from the map's visibility and sound areas.
    pub fn room_of(&self, p: [f32; 3]) -> String {
        let mut best: Option<&Room> = None;
        for r in &self.rooms {
            let d = [p[0] - r.center[0], p[1] - r.center[1], p[2] - r.center[2]];
            let l = rotate_inverse(d, r.rot);
            let inside = (0..3).all(|i| l[i].abs() <= r.half[i] + 0.05);
            if !inside {
                continue;
            }
            if best.is_none_or(|b| (r.priority, r.volume) < (b.priority, b.volume)) {
                best = Some(r);
            }
        }
        if let Some(b) = best {
            return b.label.clone();
        }
        // Not inside any: the nearest one's name.
        let mut near: Option<(f32, &Room)> = None;
        for r in &self.rooms {
            let d2: f32 = (0..3).map(|i| (p[i] - r.center[i]).powi(2)).sum();
            if near.is_none_or(|(b, _)| d2 < b) {
                near = Some((d2, r));
            }
        }
        match near {
            Some((d2, r)) if d2.sqrt() < 25.0 => format!("near {}", r.label),
            _ => String::from("—"),
        }
    }

    pub fn entity(&self, name: &str) -> Option<&Entity> {
        self.ent_index.get(name).map(|&i| &self.entities[i])
    }
    pub fn area(&self, name: &str) -> Option<&Area> {
        self.area_index.get(name).map(|&i| &self.areas[i])
    }
    /// Position of an entity or, failing that, an area of that name.
    pub fn position_of(&self, name: &str) -> Option<[f32; 3]> {
        self.entity(name).map(|e| e.pos).or_else(|| self.area(name).map(|a| a.pos))
    }
}

// ----------------------------------------------------------------------------------------------

pub struct GameData {
    pub root: PathBuf,
    pub cfg: Configs,
    pub maps: Vec<MapData>,
}

impl GameData {
    pub fn load(root: &Path, progress: &dyn Fn(&str)) -> Result<GameData> {
        if !root.join("config").join("item_randomization.cfg").exists() {
            bail!("{} doesn't look like the Amnesia: The Bunker folder (no config/item_randomization.cfg)", root.display());
        }
        progress("Reading config files");
        let cfg = load_configs(root)?;
        progress("Indexing entity definitions");
        let defs = EntDefs::new(root);
        let meshes = crate::walls::Meshes::new(root);
        // The maps are independent: each is read and traced on its own thread, with its own copy
        // of the file indexes. Progress messages come back here, since `progress` stays on this thread.
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let results: Vec<Result<MapData>> = std::thread::scope(|s| {
            let handles: Vec<_> = MAPS
                .iter()
                .map(|&m| {
                    let (tx, mut defs, mut meshes) = (tx.clone(), defs.clone(), meshes.fresh());
                    s.spawn(move || -> Result<MapData> {
                        let _ = tx.send(format!("Reading map {}", map_display_name(m)));
                        let mut md = load_map(root, m, &mut defs).map_err(|e| anyhow!("map {m}: {e:#}"))?;
                        let _ = tx.send(format!("Tracing the walls of {}", map_display_name(m)));
                        // where a player can be: path nodes, crawlspaces, ladders, the start, and the pickups
                        let mut seeds: Vec<[f32; 3]> = md.areas.iter().filter(|a| matches!(a.kind.as_str(), "PathNode" | "PlayerStart" | "Crawl" | "Ladder")).map(|a| a.pos).collect();
                        seeds.extend(md.entities.iter().filter(|e| e.kind == EntKind::Pickup).map(|e| e.pos));
                        match crate::walls::map_walls(root, m, &mut meshes, &seeds) {
                            Ok(w) => md.walls = w,
                            Err(e) => md.walls_error = Some(format!("{e:#}")),
                        }
                        let _ = tx.send(format!("Finished {}", map_display_name(m)));
                        Ok(md)
                    })
                })
                .collect();
            drop(tx);
            for msg in rx {
                progress(&msg);
            }
            handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("a map loader thread panicked")))).collect()
        });
        let maps = results.into_iter().collect::<Result<Vec<_>>>()?;
        Ok(GameData { root: root.to_path_buf(), cfg, maps })
    }

    pub fn map(&self, name: &str) -> Option<&MapData> {
        self.maps.iter().find(|m| m.name == name)
    }
}

/// Where the game usually is.
const GAME_DIR: &str = "Amnesia The Bunker";

/// Whether `p` is the game's install folder.
fn is_game_folder(p: &Path) -> bool {
    p.join("config").join("item_randomization.cfg").exists()
}

/// The game folder for a folder someone picked: the game folder itself, or a Steam library (or
/// its steamapps or common folder) that holds it.
pub fn resolve_game_folder(p: &Path) -> Option<PathBuf> {
    [p.to_path_buf(), p.join(GAME_DIR), p.join("common").join(GAME_DIR), p.join("steamapps").join("common").join(GAME_DIR)]
        .into_iter()
        .find(|c| is_game_folder(c))
}

pub fn find_game_folder() -> Option<PathBuf> {
    // Steam's own folders: the game may be in one of them or in another library they list
    let mut steams: Vec<PathBuf> = vec![];
    if let Some(h) = dirs::home_dir() {
        for steam in [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam", "snap/steam/common/.local/share/Steam"] {
            steams.push(h.join(steam));
        }
    }
    if cfg!(windows) {
        steams.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
        steams.push(PathBuf::from(r"D:\SteamLibrary"));
    }
    let mut candidates = vec![];
    for s in &steams {
        candidates.push(s.join("steamapps").join("common").join(GAME_DIR));
        if let Ok(txt) = fs::read_to_string(s.join("steamapps").join("libraryfolders.vdf")) {
            for line in txt.lines() {
                if let Some(rest) = line.trim().strip_prefix("\"path\"") {
                    let p = rest.trim().trim_matches('"').replace("\\\\", "\\");
                    candidates.push(PathBuf::from(p).join("steamapps").join("common").join(GAME_DIR));
                }
            }
        }
    }
    candidates.into_iter().find(|p| is_game_folder(p))
}

#[cfg(test)]
mod tests {
    use super::pretty_room;
    #[test]
    fn room_names() {
        assert_eq!(pretty_room("VisibilityArea_officerLounge_2"), "Officer Lounge");
        assert_eq!(pretty_room("VisibilityArea_big_room"), "Big Room");
        assert_eq!(pretty_room("SoundOcclusion_CellsA"), "Cells A");
        assert_eq!(pretty_room("Soundscape_On_TortureRoom"), "Torture Room");
        assert_eq!(pretty_room("VisibilityArea_StratOperation"), "Strat Operation");
    }
}

#[cfg(test)]
mod folder_tests {
    use super::*;
    #[test]
    fn finds_and_resolves_game_folder() {
        let Some(g) = find_game_folder() else { return }; // game not installed here
        let lib = g.parent().unwrap().parent().unwrap().parent().unwrap(); // the Steam library
        for p in [g.clone(), g.parent().unwrap().to_path_buf(), lib.join("steamapps"), lib.to_path_buf()] {
            assert_eq!(resolve_game_folder(&p).as_deref(), Some(g.as_path()), "from {}", p.display());
        }
        assert_eq!(resolve_game_folder(Path::new("/")), None);
        println!("game at {}", g.display());
    }
}
