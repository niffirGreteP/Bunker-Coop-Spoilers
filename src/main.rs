mod app;
mod data;
mod mem;
mod report;
mod rng;
mod save;
mod settings;
mod sim;
mod walls;

use std::path::PathBuf;

const USAGE: &str = "\
bunker-spoiler — where things are in a Bunker Co-op world seed

With no arguments it opens the window (`bunker-spoiler 31904` opens it on that seed). Command line:
  bunker-spoiler --seed N [--preset 0-4] [--ngplus 0|1] [--settings a,b,c,...] [--game DIR]
      prints the spoiler log
  bunker-spoiler --seed N ... --check SAVE.sav
      compares the prediction with a saved game of that seed
  bunker-spoiler --logs [--game DIR]
      lists the worlds found in BunkerCoop.log
Presets: 0 Very Easy, 1 Easy, 2 Normal, 3 Hard, 4 Very Hard (default 4, New Game+ on).";

fn main() -> anyhow::Result<()> {
    mem::tune();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return app::run(None);
    }
    if args.len() == 1 && args[0].parse::<i64>().is_ok() {
        return app::run(Some(args[0].clone()));
    }
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let root = get("--game").map(PathBuf::from).or_else(data::find_game_folder).ok_or_else(|| anyhow::anyhow!("couldn't find the game folder; pass --game DIR"))?;

    if args.iter().any(|a| a == "--logs") {
        for w in save::worlds_from_logs(&root) {
            println!("seed {:<10} difficulty {:<4} NG+ {:<5} settings {}   [{}]", w.seed,
                w.difficulty.map(|d| d.to_string()).unwrap_or("?".into()),
                w.new_game_plus.map(|b| b.to_string()).unwrap_or("?".into()),
                w.settings.clone().unwrap_or("?".into()), w.source);
        }
        return Ok(());
    }

    let seed: i32 = get("--seed").ok_or_else(|| anyhow::anyhow!("--seed is required\n\n{USAGE}"))?.parse()?;
    let gd = data::GameData::load(&root, &|m| eprintln!("{m}…"))?;
    mem::release();
    let ngp = get("--ngplus").map(|v| v == "1" || v == "true").unwrap_or(true);
    let st = match get("--settings") {
        Some(s) => settings::Settings::from_id_list(&gd.cfg, &s, ngp)?,
        None => settings::Settings::preset(&gd.cfg, get("--preset").and_then(|p| p.parse().ok()).unwrap_or(4), ngp),
    };
    let sp = sim::generate(&gd, &st, seed);

    if let Some(savep) = get("--check") {
        let sv = save::read_save(&PathBuf::from(&savep))?;
        println!("save: world seed {:?}, visited {:?}", sv.world_seed, sv.visited);
        if sv.world_seed.is_some_and(|s| s != seed) {
            println!("note: the save's world seed differs from --seed");
        }
        if let Ok(ss) = save::read_seeds(&PathBuf::from(&savep)) {
            let same = |a: &[(String, i32)], b: &[(String, i32)]| !a.is_empty() && a == b;
            println!("randomizer seeds in the save: items {}, props (bricks, barrels, gas canisters) {}",
                if same(&ss.items, &sp.item_seeds) { "match" } else { "differ (another world or other settings)" },
                if same(&ss.props, &sp.prop_seeds) { "match" } else { "differ" });
        }
        for c in save::check(&sp, &sv) {
            println!("{:<18} {}/{} agree", data::map_display_name(&c.map), c.agree, c.compared);
            for m in &c.mismatches {
                println!("    {m}");
            }
        }
        return Ok(());
    }
    print!("{}", report::text(&gd, &st, &sp));
    Ok(())
}
