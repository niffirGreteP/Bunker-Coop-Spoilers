//! Reading the game's .sav files, to check a spoiler against a game that was actually played.
//!
//! A save is a 4-byte header followed by a zlib stream. Inside, each visited map is a block that
//! starts at its `msDisplayNameEntry`; entities are stored by name with an `mbActive` flag.
//! Picked-up items are gone from the save, so only the entities still present can be compared.

use crate::sim::Spoiler;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

pub struct SaveInfo {
    pub world_seed: Option<i32>,
    pub visited: Vec<String>,
    /// map name -> (entity name -> active)
    pub maps: HashMap<String, HashMap<String, bool>>,
}

fn find(h: &[u8], n: &[u8], from: usize) -> Option<usize> {
    if from >= h.len() {
        return None;
    }
    h[from..].windows(n.len()).position(|w| w == n).map(|p| p + from)
}

fn cstr(d: &[u8], at: usize) -> &[u8] {
    let end = d[at..].iter().position(|&b| b == 0).map(|p| at + p).unwrap_or(d.len());
    &d[at..end]
}

fn decompress(path: &Path) -> Result<Vec<u8>> {
    let raw = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if raw.len() < 6 || raw[4] != 0x78 {
        bail!("{} isn't a save file this tool understands", path.display());
    }
    let mut d = vec![];
    flate2::read::ZlibDecoder::new(&raw[4..]).read_to_end(&mut d).context("decompressing the save")?;
    Ok(d)
}

pub fn read_save(path: &Path) -> Result<SaveInfo> {
    let d = decompress(path)?;

    let world_seed = d
        .windows(14)
        .rposition(|w| w == b"CoopWorldSeed\0")
        .and_then(|p| std::str::from_utf8(cstr(&d, p + 14)).ok()?.parse().ok());

    let mut visited = vec![];
    let mut p = 0;
    while let Some(i) = find(&d, b"mvVisitedMaps_", p) {
        // mvVisitedMaps_<n>_\0 + 5 zero bytes + \x01 + name\0
        let after = match find(&d, b"\0", i) {
            Some(z) => z + 1,
            None => break,
        };
        if after + 6 < d.len() && d[after + 5] == 1 {
            let name = String::from_utf8_lossy(cstr(&d, after + 6)).to_string();
            if !name.is_empty() && !visited.contains(&name) {
                visited.push(name);
            }
        }
        p = i + 1;
    }

    // Map blocks
    let key = b"msDisplayNameEntry\0\x17\0\0\0";
    let mut blocks: Vec<(usize, String)> = vec![];
    let mut p = 0;
    while let Some(i) = find(&d, key, p) {
        let name = String::from_utf8_lossy(cstr(&d, i + key.len())).replace('-', "_");
        blocks.push((i, name));
        p = i + 1;
    }
    let mut maps = HashMap::new();
    for (bi, (start, name)) in blocks.iter().enumerate() {
        let end = blocks.get(bi + 1).map(|b| b.0).unwrap_or(d.len());
        let blk = &d[*start..end];
        let mut ents = HashMap::new();
        let nk = b"msName\0\x17\0\0\0";
        // Each entity has a record of its own (msName ... mbActive) and others (mesh etc.) that
        // repeat the name; take the flag only from a record that has it before the next name.
        let mut starts: Vec<usize> = vec![];
        let mut q = 0;
        while let Some(i) = find(blk, nk, q) {
            starts.push(i);
            q = i + 1;
        }
        for (k, &i) in starts.iter().enumerate() {
            let s = i + nk.len();
            let n = cstr(blk, s);
            if n.is_empty() || n.len() > 200 {
                continue;
            }
            let lim = starts.get(k + 1).copied().unwrap_or(blk.len()).min(s + n.len() + 400);
            if let Some(a) = find(&blk[..lim], b"mbActive\0", s + n.len()) {
                if a + 13 < blk.len() {
                    ents.entry(String::from_utf8_lossy(n).to_string()).or_insert(blk[a + 13] == 1);
                }
            }
        }
        maps.insert(name.clone(), ents);
    }
    Ok(SaveInfo { world_seed, visited, maps })
}

pub struct MapCheck {
    pub map: String,
    pub compared: usize,
    pub agree: usize,
    pub mismatches: Vec<String>,
}

/// Compare the spoiler's on/off decisions with the entities found in the save.
pub fn check(sp: &Spoiler, save: &SaveInfo) -> Vec<MapCheck> {
    let mut out = vec![];
    for m in &sp.maps {
        if !save.visited.contains(&m.name) {
            continue;
        }
        let Some(ents) = save.maps.get(&m.name) else { continue };
        let mut mc = MapCheck { map: m.name.clone(), compared: 0, agree: 0, mismatches: vec![] };
        for (name, on) in &m.active {
            let Some(&saved) = ents.get(name) else { continue };
            mc.compared += 1;
            if saved == *on {
                mc.agree += 1;
            } else if mc.mismatches.len() < 30 {
                mc.mismatches.push(format!("{name}: predicted {}, save has {}", onoff(*on), onoff(saved)));
            }
        }
        out.push(mc);
    }
    out
}

fn onoff(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

// ----------------------------------------------------------------------------------------------
// BunkerCoop.log

#[derive(Clone, Debug)]
pub struct LoggedWorld {
    pub seed: i32,
    pub difficulty: Option<i32>,
    pub new_game_plus: Option<bool>,
    pub settings: Option<String>,
    pub source: String,
}

/// The co-op games in the mod's logs, newest last.
pub fn worlds_from_logs(game_root: &Path) -> Vec<LoggedWorld> {
    let mut out: Vec<LoggedWorld> = vec![];
    for f in ["BunkerCoop.previous.log", "BunkerCoop.log"] {
        let Ok(txt) = std::fs::read(game_root.join(f)) else { continue };
        let txt = String::from_utf8_lossy(&txt);
        for line in txt.lines() {
            if let Some(i) = line.find("World settings from the host: seed ") {
                // seed N, difficulty D, new game+ X, first playthrough Y, settings a,b,..., at save S
                let rest = &line[i + "World settings from the host: seed ".len()..];
                let field = |key: &str| -> Option<&str> {
                    let j = rest.find(key)? + key.len();
                    let s = &rest[j..];
                    Some(s.split(", ").next().unwrap_or(s).trim())
                };
                let seed = rest.split(',').next().and_then(|s| s.trim().parse().ok());
                let settings = rest.find("settings ").map(|j| {
                    let s = &rest[j + 9..];
                    s.split(", at save").next().unwrap_or(s).trim().trim_end_matches(',').to_string()
                });
                if let Some(seed) = seed {
                    out.push(LoggedWorld {
                        seed,
                        difficulty: field("difficulty ").and_then(|v| v.parse().ok()),
                        new_game_plus: field("new game+ ").map(|v| v == "1"),
                        settings,
                        source: format!("{f} (joined a host)"),
                    });
                }
            } else if let Some(i) = line.find("new game with the chosen world seed ") {
                if let Ok(seed) = line[i + "new game with the chosen world seed ".len()..].trim().parse() {
                    out.push(LoggedWorld { seed, difficulty: None, new_game_plus: None, settings: None, source: format!("{f} (hosted)") });
                }
            }
        }
    }
    // keep the last mention of each distinct world
    let mut uniq: Vec<LoggedWorld> = vec![];
    for w in out {
        uniq.retain(|u| !(u.seed == w.seed && u.settings == w.settings));
        uniq.push(w);
    }
    uniq
}

// ----------------------------------------------------------------------------------------------
// The randomizer's per-map seeds kept in a save

/// The randomizer's per-map seeds as a save keeps them (`mvMapItemData` and `mvMapPropData`): both
/// come from the world seed, so they show whether a save is of the world being checked.
#[derive(Clone, Debug, Default)]
pub struct SaveSeeds {
    pub items: Vec<(String, i32)>,
    pub props: Vec<(String, i32)>,
}

/// The elements of a script array of per-map data: (msMapName, mlRandomSeed) of each.
fn seed_array(d: &[u8], array: &str) -> Vec<(String, i32)> {
    let elem = format!("{array}_");
    let name_key = b"msMapName\0tString\0";
    let seed_key = b"mlRandomSeed\0int32\0";
    let mut out: Vec<(String, i32)> = vec![];
    let mut p = 0;
    while let Some(i) = find(d, elem.as_bytes(), p) {
        p = i + 1;
        // an element starts "<array>_<n>_\0"
        let rest = &d[i + elem.len()..];
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 || rest.get(digits) != Some(&b'_') || rest.get(digits + 1) != Some(&0) {
            continue;
        }
        let lim = (i + 16384).min(d.len());
        let end = find(&d[..lim], elem.as_bytes(), i + 1).unwrap_or(lim);
        let blk = &d[i..end];
        // each value is a type name, then 13 bytes ending in 0x01, then the value
        let (Some(n), Some(v)) = (find(blk, name_key, 0), find(blk, seed_key, 0)) else { continue };
        let (n, v) = (n + name_key.len() + 14, v + seed_key.len() + 14);
        if v + 4 > blk.len() || n >= blk.len() || blk[n - 1] != 1 || blk[v - 1] != 1 {
            continue;
        }
        let name = String::from_utf8_lossy(cstr(blk, n)).to_string();
        let seed = i32::from_le_bytes([blk[v], blk[v + 1], blk[v + 2], blk[v + 3]]);
        if !name.is_empty() && !out.iter().any(|(m, _)| *m == name) {
            out.push((name, seed));
        }
    }
    out
}

pub fn read_seeds(path: &Path) -> Result<SaveSeeds> {
    let d = decompress(path)?;
    Ok(SaveSeeds { items: seed_array(&d, "mvMapItemData"), props: seed_array(&d, "mvMapPropData") })
}
