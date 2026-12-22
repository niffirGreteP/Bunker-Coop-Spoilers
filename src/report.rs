//! The spoiler as plain text (for export and the command line).

use crate::data::*;
use crate::settings::Settings;
use crate::sim::*;
use std::fmt::Write;

pub fn fmt_pos(p: [f32; 3]) -> String {
    format!("({:.1}, {:.1}, {:.1})", p[0], p[1], p[2])
}

pub fn text(gd: &GameData, st: &Settings, sp: &Spoiler) -> String {
    let mut o = String::new();
    let preset = st.matching_preset(&gd.cfg).map(|p| PRESETS[p]).unwrap_or("Custom");
    let _ = writeln!(o, "Amnesia: The Bunker (Bunker Co-op) — spoiler log");
    let _ = writeln!(o, "World seed {}   difficulty {}   New Game+ {}", sp.seed, preset, if sp.new_game_plus { "on" } else { "off" });
    let _ = writeln!(o, "Settings {}", st.id_list(&gd.cfg));
    let _ = writeln!(o);

    let _ = writeln!(o, "== Key items");
    if let Some((m, e, a)) = &sp.comms_key {
        let room = sp.map(m).and_then(|mr| mr.items.iter().find(|i| &i.entity == e)).map(|i| i.room.clone()).unwrap_or_default();
        let _ = writeln!(o, "Communications key: {} — {} ({}), {}'s note points to it", map_display_name(m), room, e, a);
    }
    if sp.fuses_needed > 0 {
        let _ = writeln!(o, "Fuses needed: {}   fuse boxes already powered: {}", sp.fuses_needed,
            if sp.fuse_boxes_powered.is_empty() { "none".to_string() } else { sp.fuse_boxes_powered.iter().map(|m| map_display_name(m)).collect::<Vec<_>>().join(", ") });
    }
    for m in &sp.maps {
        for i in m.items.iter().filter(|i| i.ty == T_FUSE || i.ty == T_POCKETBAG) {
            let _ = writeln!(o, "{}: {} — {} ({}) {}", item_display_name(i.ty), map_display_name(&m.name), i.room, i.entity, fmt_pos(i.pos));
        }
    }
    let _ = writeln!(o);

    let _ = writeln!(o, "== Codes");
    for c in &sp.codes {
        let _ = writeln!(o, "{:<10} {:04}   lock {}", c.name, c.code, c.lock);
    }
    let _ = writeln!(o);

    let _ = writeln!(o, "== Lockers");
    for l in &sp.lockers {
        let _ = writeln!(o, "{:<8} moved to {} — {} ({}), code {}", l.name, map_display_name(&l.level), l.room, l.area,
            l.code.map(|c| format!("{c:04}")).unwrap_or_default());
    }
    if !sp.hub_lockers.is_empty() {
        let _ = writeln!(o, "Still in the Officer Hub: {}", sp.hub_lockers.join(", "));
    }
    let _ = writeln!(o);

    for m in &sp.maps {
        let _ = writeln!(o, "== {}", map_display_name(&m.name));
        let mut items = m.items.clone();
        items.sort_by(|a, b| a.ty.cmp(&b.ty).then(a.room.cmp(&b.room)));
        for i in &items {
            let _ = writeln!(o, "  {:<18} {:<24} {:<34} {}{}", item_display_name(i.ty), i.room, i.entity, fmt_pos(i.pos),
                if i.note.is_empty() { String::new() } else { format!("  [{}]", i.note) });
        }
        if !m.corpses.is_empty() {
            let _ = writeln!(o, "  -- corpses and dog tags");
            for c in &m.corpses {
                let _ = writeln!(o, "  {:<22} {:<24} dog tag {}{}", c.name, c.room, c.dogtag,
                    c.code.as_ref().map(|(n, v)| format!(" — {n} code {v:04}")).unwrap_or_default());
            }
        }
        if !m.traps.is_empty() {
            let _ = writeln!(o, "  -- traps");
            for t in &m.traps {
                let _ = writeln!(o, "  {:<8} {:<24} {:<26} {}", t.kind.map(|k| TRAP_TYPES[k]).unwrap_or("?"), t.room, t.entity, fmt_pos(t.pos));
            }
        }
        if !m.props.is_empty() {
            let _ = writeln!(o, "  -- bricks and props");
            // bricks first
            for ty in [PROP_BRICK, 0, 2] {
                for p in m.props.iter().filter(|p| p.kind == ty) {
                    let _ = writeln!(o, "  {:<16} {:<24} {:<26} {}{}", PROP_TYPES[ty], p.room, p.entity, fmt_pos(p.pos), if p.fixed { "  [always there]" } else { "" });
                }
            }
        }
        if !m.rats.is_empty() {
            let _ = writeln!(o, "  -- rats");
            for r in &m.rats {
                let what = if r.hole { "rat hole" } else if r.active { "feeding" } else { "not used" };
                let corpse = r.corpse.as_ref().map(|c| format!("  [corpse {c}]")).unwrap_or_default();
                let _ = writeln!(o, "  {:<16} {:<24} {:<26} {}{corpse}", what, r.room, r.area, fmt_pos(r.pos));
            }
        }
        let _ = writeln!(o);
    }
    if !sp.warnings.is_empty() {
        let _ = writeln!(o, "== Notes");
        for w in &sp.warnings {
            let _ = writeln!(o, "  {w}");
        }
    }
    o
}
