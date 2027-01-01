use puc::{calc::Wave, positions, variants};

fn variant(key: &str) -> &'static variants::Variant {
    variants::select(Some(key)).unwrap()[0]
}

#[test]
fn flag_zombies_only_appear_in_flag_waves() {
    let flag = variant("flag");
    assert!(positions::x_at(flag, Wave::Normal, &[], 800).is_none());
    assert!(positions::x_at(flag, Wave::Flag, &[], 800).is_some());
}

#[test]
fn a_digger_turns_as_it_starts_to_surface() {
    let digging = positions::track(variant("digger"), Wave::Normal, &[], None);
    let returning = positions::track(variant("digger_reverse"), Wave::Normal, &[], None);
    let crossing = digging
        .ticks()
        .iter()
        .position(|x| x.is_some_and(|(left, _)| left < 10.0))
        .unwrap();
    let turn = returning.ticks().iter().position(Option::is_some).unwrap();
    assert_eq!(turn, crossing + 1);
    assert!(digging.at(3000).is_none() && returning.at(3000).is_some());
    assert!(digging
        .ticks()
        .iter()
        .zip(returning.ticks())
        .any(|(down, up)| down.is_some() && up.is_some() && down != up));
}

#[test]
fn swimmers_and_walkers_have_separate_ranges_during_both_transitions() {
    let riders = positions::track(variant("dolphin_swim"), Wave::Normal, &[], None);
    let walkers = positions::track(variant("dolphin"), Wave::Normal, &[], None);
    let mut together = riders
        .ticks()
        .iter()
        .zip(walkers.ticks())
        .filter_map(|(&s, &w)| s.zip(w));
    let (swimming, jumping) = together.next().unwrap();
    assert!(swimming.1 < jumping.0 && jumping.0 < jumping.1);
    // A rider may already have crossed the shore threshold and still be waiting for
    // its next moving update. The two ranges can overlap near that threshold.
    assert!(together.any(|(swim, ashore)| ashore.0 < swim.0 && ashore.1 < swim.1));

    let snorkels = positions::track(variant("snorkel"), Wave::Normal, &[], None);
    let ashore = positions::track(variant("snorkel_ashore"), Wave::Normal, &[], None);
    assert!(snorkels
        .ticks()
        .iter()
        .zip(ashore.ticks())
        .any(|(&s, &a)| s.zip(a).is_some_and(|(swim, walk)| walk.1 < swim.0)));
}

#[test]
fn a_flag_zombie_frozen_while_entering_the_pool_has_one_trajectory() {
    let flag = variant("duck_flag");
    let before = positions::x_at(flag, Wave::Flag, &[], 549).unwrap();
    let frozen = positions::x_at(flag, Wave::Flag, &[550], 800).unwrap();
    let after = positions::x_at(flag, Wave::Flag, &[550], 1100).unwrap();
    assert_eq!(before, frozen);
    assert!(after.0 < frozen.0 && after.0 == after.1);

    let track = positions::track(flag, Wave::Flag, &[], None);
    let edge = track
        .ticks()
        .iter()
        .position(|x| x.is_some_and(|(x, _)| x <= -6.0))
        .unwrap() as i32;
    let exit = edge + 1 + 40;
    let last_wet = positions::x_at(flag, Wave::Flag, &[exit], exit + 350).unwrap();
    let dry = positions::x_at(flag, Wave::Flag, &[exit + 1], exit + 350).unwrap();
    assert!(last_wet.0 < dry.0 && last_wet.0 == last_wet.1);
}

#[test]
fn ice_stops_movement_only_after_spawn() {
    let before = positions::garg_x(&[], 499);
    assert_eq!(positions::garg_x(&[500], 600), before);
    assert_eq!(
        positions::garg_x(&[0, 601], 600),
        positions::garg_x(&[], 600)
    );
    assert!(positions::garg_x(&[], 600).0 < before.0);
    assert!(positions::garg_x(&[500], 1500).0 < before.0);
}
