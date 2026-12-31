use super::*;

const TYPES: [ZombieType; 12] = [
    ZombieType::Regular,
    ZombieType::Newspaper,
    ZombieType::ScreenDoor,
    ZombieType::Football,
    ZombieType::PoleVaulting,
    ZombieType::JackInTheBox,
    ZombieType::Ladder,
    ZombieType::Flag,
    ZombieType::Balloon,
    ZombieType::Catapult,
    ZombieType::Pogo,
    ZombieType::Gargantuar,
];

#[test]
fn all_ticks_match_single_ticks() {
    for t in TYPES {
        let w = Walk::land(t).unwrap();
        for ice in [&[][..], &[1][..], &[30, 80][..], &[-100][..]] {
            let (lo, hi) = w.dx_all(ice, 400);
            for tick in (0..=400).step_by(37).chain([400]) {
                let i = tick as usize;
                assert_eq!((lo[i], hi[i]), w.dx_at(ice, tick), "{t:?} {ice:?} {tick}");
            }
        }
    }
}

#[test]
fn paths_bound_the_population() {
    for t in TYPES {
        let w = Walk::land(t).unwrap();
        for ice in [&[][..], &[1][..], &[300, 1000][..]] {
            let (lo, hi) = w.dx_all(ice, 900);
            let fast = w.dx_path(ice, 900, true);
            let slow = w.dx_path(ice, 900, false);
            for i in 0..=900 {
                assert!(lo[i] <= slow[i] && fast[i] <= hi[i], "{t:?} {ice:?} {i}");
            }
        }
    }
}

#[test]
fn carried_slowdown_matches_ice_before_the_walk() {
    // A walk starting 100 ticks after an ice (already unfrozen) = the chilled continuation.
    let w = Walk::land(ZombieType::Pogo).unwrap();
    let (lo, _) = w.dx_all(&[-99], 2100);
    assert_eq!(lo[1899] - lo[1898], 2949); // chilled step of 0.45
    assert_eq!(lo[1900] - lo[1899], 7373); // normal again from update 1900
}

#[test]
fn far_left_and_long_walks() {
    // x < 0 used to index a histogram out of bounds.
    let (dx_min, dx_max) = Walk::land(ZombieType::Ladder).unwrap().dx_at(&[], 2300);
    assert!(dx_max > 780 * UNIT && dx_min < dx_max);
    // Walks over 1000 px used to be clamped by a 1000 px sentinel.
    let (dx_min, _) = Walk::land(ZombieType::Balloon).unwrap().dx_at(&[], 4000);
    assert_eq!(dx_min, 3768 * 4000);
}

#[test]
fn door_walks_like_regular() {
    // ScreenDoor picks walk or walk2 at random like the other common zombies.
    let a = Walk::land(ZombieType::ScreenDoor)
        .unwrap()
        .dx_all(&[1], 600);
    let b = Walk::land(ZombieType::Regular).unwrap().dx_all(&[1], 600);
    assert_eq!(a, b);
    assert_eq!(
        zombie_data(ZombieType::Regular)
            .alt_anim
            .as_ref()
            .unwrap()
            .len(),
        41
    );
}

#[test]
fn range_matches_all() {
    let w = Walk::land(ZombieType::Regular).unwrap();
    for ice in [&[][..], &[1][..], &[300, 1000][..]] {
        let (lo, hi) = w.dx_all(ice, 900);
        let (rl, rh) = w.dx_range(ice, 400, 900);
        assert_eq!((&lo[400..], &hi[400..]), (&rl[..], &rh[..]), "{ice:?}");
    }
}
