use super::{Walk, ZombieType};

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
fn distance_queries_agree_and_bound_individual_walks() {
    for ty in TYPES {
        let walk = Walk::land(ty).unwrap();
        for ice in [&[][..], &[1], &[30, 80], &[300, 1000], &[-100]] {
            let (lo, hi) = walk.dx_all(ice, 900);
            let (left, right) = walk.dx_range(ice, 400, 900);
            assert_eq!(
                (&lo[400..], &hi[400..]),
                (&left[..], &right[..]),
                "{ty:?} {ice:?}"
            );
            for tick in [0, 1, 40, 300, 450, 900] {
                let i = tick as usize;
                assert_eq!(
                    walk.dx_at(ice, tick),
                    (lo[i], hi[i]),
                    "{ty:?} {ice:?} {tick}"
                );
            }
            for fast in [false, true] {
                let path = walk.dx_path(ice, 900, fast);
                for i in 0..=900 {
                    assert!((lo[i]..=hi[i]).contains(&path[i]), "{ty:?} {ice:?} {i}");
                }
            }
        }
    }
}

#[test]
fn a_walk_starting_while_chilled_recovers_its_normal_speed() {
    let walk = Walk::land(ZombieType::Pogo).unwrap();
    let (normal, _) = walk.dx_all(&[], 2100);
    let (chilled, _) = walk.dx_all(&[-99], 2100);
    assert!(0 < chilled[100] && chilled[100] < normal[100]);
    assert_eq!(chilled[2100] - chilled[2000], normal[2100] - normal[2000]);
}

#[test]
fn long_walks_keep_moving_past_the_lawn() {
    for ty in [ZombieType::Ladder, ZombieType::Balloon] {
        let walk = Walk::land(ty).unwrap();
        let (lo, hi) = walk.dx_at(&[], 5000);
        let (later_lo, later_hi) = walk.dx_at(&[], 6000);
        assert!(lo <= hi && later_lo <= later_hi && later_lo > lo && later_hi > hi);
    }
}

#[test]
fn a_screen_door_does_not_change_walking_speed() {
    let distances = |ty| Walk::land(ty).unwrap().dx_all(&[1], 600);
    assert_eq!(
        distances(ZombieType::ScreenDoor),
        distances(ZombieType::Regular)
    );
}
