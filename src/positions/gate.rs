//! Probe comparison against the emulator harness (`COV_EXE` = path to cov.exe). Run with
//! `cargo test --release gate -- --ignored --nocapture`.

use super::chain::{self, Path, Side};
use crate::zmc::ZombieType;
use std::collections::BTreeMap;

fn cov(
    scene: &str,
    ty: &str,
    dx: Option<f32>,
    x0: i64,
    ticks: i32,
    ice: &[(i32, i32)],
) -> BTreeMap<i32, f64> {
    let exe = std::env::var("COV_EXE").expect("COV_EXE");
    let mut args: Vec<String> = vec![
        scene.into(),
        ty.into(),
        "2".into(),
        dx.map_or("-".into(), |v| v.to_string()),
        x0.to_string(),
        ticks.to_string(),
        "1".into(),
    ];
    for &(t, f) in ice {
        args.push(t.to_string());
        args.push(f.to_string());
    }
    let out = std::process::Command::new(exe)
        .args(&args)
        .output()
        .unwrap();
    let s = String::from_utf8(out.stdout).unwrap();
    let mut m = BTreeMap::new();
    for l in s.lines().skip(1) {
        let mut it = l.split_whitespace();
        let (Some(t), Some(x)) = (it.next(), it.next()) else {
            continue;
        };
        if let (Ok(t), Ok(x)) = (t.parse::<i32>(), x.parse::<f64>()) {
            m.insert(t, x);
        }
    }
    m
}

// Freeze length per ice for a side (shortest for Fast, longest for Slow; land rules).
fn lengths(side: Side, ice: &[i32]) -> Vec<(i32, i32)> {
    let mut prev: Option<i32> = None;
    ice.iter()
        .map(|&t| {
            let primary = prev.is_none_or(|p| t - p >= 2000);
            prev = Some(t);
            let f = match (primary, side) {
                (true, Side::Fast) => 400,
                (true, Side::Slow) => 600,
                (false, Side::Fast) => 300,
                (false, Side::Slow) => 400,
            };
            (t, f)
        })
        .collect()
}

fn compare(name: &str, p: &Path, c: &BTreeMap<i32, f64>) {
    let mut worst: BTreeMap<u8, (f64, i32)> = BTreeMap::new();
    let mut first_bad: Option<(i32, u8, f64, f64)> = None;
    for (&t, &x) in c {
        let Some(&px) = p.x.get(t as usize) else {
            continue;
        };
        let ph = p.phase[t as usize];
        let d = (px - x).abs();
        let e = worst.entry(ph).or_insert((0.0, 0));
        if d > e.0 {
            *e = (d, t);
        }
        if d > 0.01 && first_bad.is_none() {
            first_bad = Some((t, ph, px, x));
        }
    }
    let cov_end = c.keys().last().copied().unwrap_or(0);
    println!(
        "{name}: len sim {} cov_last {} | worst per phase {:?} | first >0.01 {:?}",
        p.x.len(),
        cov_end,
        worst,
        first_bad
    );
}

#[test]
#[ignore]
fn gate_zomboni() {
    for (x0, side) in [(800, Side::Fast), (809, Side::Slow)] {
        let pop = chain::lock(0.0, x0);
        for ice in [&[][..], &[100][..]] {
            let p = chain::zomboni(side, &pop, 9000);
            let c = cov("day", "zomboni", None, x0, 9000, &lengths(side, ice));
            compare(&format!("zomboni x0={x0} ice={ice:?}"), &p, &c);
        }
    }
}

type Run = fn(Side, &chain::Pop, &[i32], i32) -> Path;

fn gate(
    name: &str,
    ty: &str,
    scene: &str,
    run: Run,
    sides: &[(f32, i64, Side)],
    ices: &[&[i32]],
    ticks: i32,
) {
    for &(dx, x0, side) in sides {
        let pop = chain::lock(dx, x0);
        for ice in ices {
            let p = run(side, &pop, ice, ticks);
            let c = cov(scene, ty, Some(dx), x0, ticks, &lengths(side, ice));
            compare(
                &format!("{name} dx={dx} x0={x0} {side:?} ice={ice:?}"),
                &p,
                &c,
            );
        }
    }
}

#[test]
#[ignore]
fn gate_snorkel() {
    gate(
        "snorkel",
        "snorkel",
        "pool",
        chain::snorkel,
        &[(0.68, 780, Side::Fast), (0.66, 819, Side::Slow)],
        &[&[], &[100], &[250], &[1000], &[1000, 2500], &[3500]],
        4500,
    );
}

#[test]
#[ignore]
fn gate_dolphin() {
    gate(
        "dolphin",
        "dolphin",
        "pool",
        chain::dolphin,
        &[(0.91, 780, Side::Fast), (0.89, 819, Side::Slow)],
        &[&[], &[100], &[300], &[600], &[600, 1300]],
        2200,
    );
}

#[test]
#[ignore]
fn gate_digger() {
    gate(
        "digger",
        "digger",
        "day",
        chain::digger,
        &[(0.68, 780, Side::Fast), (0.66, 819, Side::Slow)],
        &[&[], &[500], &[1350], &[1350, 3000], &[5000]],
        8000,
    );
}

fn duck_reg(side: Side, pop: &chain::Pop, ice: &[i32], t: i32) -> Path {
    chain::duck(ZombieType::Regular, side, pop, ice, t)
}

fn duck_flag(side: Side, pop: &chain::Pop, ice: &[i32], t: i32) -> Path {
    chain::duck(ZombieType::Flag, side, pop, ice, t)
}

// A common zombie picks one of two walks at random; the chain side is the extreme over both, so
// it must bound the probe: fast side never behind it, slow side never ahead.
fn bound(name: &str, p: &Path, c: &BTreeMap<i32, f64>, side: Side) {
    let mut worst = (0.0f64, 0);
    for (&t, &x) in c {
        let Some(&px) = p.x.get(t as usize) else {
            continue;
        };
        let ahead = match side {
            Side::Fast => px - x,
            Side::Slow => x - px,
        };
        if ahead > worst.0 {
            worst = (ahead, t);
        }
    }
    println!(
        "{name}: len sim {} cov_last {} | worst violation {:?}",
        p.x.len(),
        c.keys().last().unwrap(),
        worst
    );
}

#[test]
#[ignore]
fn gate_duck() {
    for &(dx, x0, side) in &[(0.37f32, 780i64, Side::Fast), (0.23, 819, Side::Slow)] {
        let pop = chain::lock(dx, x0);
        for ice in [&[][..], &[100], &[600], &[1500], &[1500, 2700]] {
            let p = duck_reg(side, &pop, ice, 7000);
            let c = cov("pool", "zombie", Some(dx), x0, 7000, &lengths(side, ice));
            bound(
                &format!("duck dx={dx} x0={x0} {side:?} ice={ice:?}"),
                &p,
                &c,
                side,
            );
        }
    }
    gate(
        "duck_flag",
        "flag",
        "pool",
        duck_flag,
        &[(0.45, 800, Side::Fast), (0.45, 800, Side::Slow)],
        &[&[], &[100], &[450], &[480], &[1500], &[1500, 2700], &[3000]],
        4000,
    );
}

fn balloon(side: Side, pop: &chain::Pop, ice: &[i32], t: i32) -> Path {
    chain::constant(ZombieType::Balloon, side, pop, ice, t)
}

fn pogo(side: Side, pop: &chain::Pop, ice: &[i32], t: i32) -> Path {
    chain::constant(ZombieType::Pogo, side, pop, ice, t)
}

#[test]
#[ignore]
fn gate_constant() {
    let ices: &[&[i32]] = &[&[], &[1], &[300, 1500]];
    gate(
        "balloon",
        "balloon",
        "day",
        balloon,
        &[(0.37, 780, Side::Fast), (0.23, 819, Side::Slow)],
        ices,
        3000,
    );
    gate(
        "pogo",
        "pogo",
        "day",
        pogo,
        &[(0.45, 780, Side::Fast), (0.45, 819, Side::Slow)],
        ices,
        2500,
    );
}
