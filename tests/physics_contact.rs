// 結合テスト（tests）: 実際の rapier を通して、自艦が海底（高さ場のコライダー）や対戦相手の NPC
// （音源の実体の球形コライダー、半径 30 m）に接触すると、C-05 の Contacted → C-11 の喪失（失敗）になる経路を確かめる。
// 出典: ownship.md U-OS-06、mission.md 3.6（海底 = SeabedCollision、敵艦 = EnemyCollision。速さは判定に使わない）、
//       requirements.md AC-067、FR-030。
// 組み方: build_headless_app（物理なし）に、TransformPlugin・RapierPhysicsPlugin・OwnShipPlugin を足す。
// 下令は実際の経路（push_command の JSON）で出し、自艦の位置を直接書き換えない。

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_rapier3d::prelude::{NoUserData, RapierPhysicsPlugin};

use silent_fleet::app::{Backend, build_headless_app};
use silent_fleet::bridge::commands;
use silent_fleet::bridge::own_ship_state;
use silent_fleet::mission::{CoreParts, FailureCause, Mission, MissionOutcome, MissionState};
use silent_fleet::ocean::OceanEnvironment;
use silent_fleet::submarine::OwnShipPlugin;
use silent_fleet::units::{Depth, Finite, Speed, WireJson};
use silent_fleet::vessels::VesselMark;

fn wj(raw: &str) -> WireJson {
    WireJson::new(raw.to_owned())
}

const FRAME_SECONDS: f32 = 0.5;
const MAX_FRAMES: usize = 6000;

fn physics_app(area: &str, settle_frames: usize) -> App {
    // primitive-ok: 試験用の値
    commands::reset_inbox();
    let mut app: App = build_headless_app(Backend::WebGl2);
    app.add_plugins((
        TransformPlugin,
        RapierPhysicsPlugin::<NoUserData>::default(),
        OwnShipPlugin,
    ));
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        FRAME_SECONDS,
    )));
    app.world_mut()
        .resource_mut::<Time<Virtual>>()
        .set_max_delta(Duration::from_secs(1));
    commands::push_command(&wj(&format!(r#"{{"kind":"sortie","areaId":"{area}"}}"#)));
    for _ in 0..settle_frames {
        app.update();
    }
    app
}

fn outcome(app: &App) -> Option<MissionOutcome> {
    match app.world().resource::<Mission>().state() {
        Some(MissionState::Ended { outcome, .. }) => Some(*outcome),
        _ => None,
    }
}

/// UQC 放送で、届く範囲（1500 m）の対戦相手の NPC の戦意を失わせる。戦意を失った NPC は追跡も魚雷の発射もしない
/// （INV-48）ので、接触より先に敵の魚雷で任務が終わらない。出撃直後の位置で全員が範囲に入る海域（沖縄沖）で使う。
fn demoralize_enemies(app: &mut App) {
    commands::push_command(&wj(r#"{"kind":"broadcast_asset","available":true}"#));
    commands::push_command(&wj(r#"{"kind":"start_broadcast"}"#));
    app.update();
    let vessels = &app.world().resource::<CoreParts>().vessels;
    let enemies: Vec<_> = vessels
        .vessel_ids()
        .into_iter()
        .filter(|id| matches!(vessels.mark_of(*id), Some(VesselMark::Enemy(_))))
        .collect();
    let lost: usize = enemies
        .iter()
        .filter(|id| vessels.morale_of(**id) == silent_fleet::vessels::Fighting::Lost)
        .count();
    assert_eq!(
        lost,
        enemies.len(),
        "放送で戦意を失わなかった対戦相手の NPC がいる（前提が成り立たない）"
    );
}

fn order(kind: &str, value: f32) {
    commands::push_command(&wj(&format!(r#"{{"kind":"{kind}","value":{value}}}"#)));
}

/// 自艦から最も近い対戦相手の NPC の（東, 北, 深度）。
fn nearest_enemy(app: &App) -> Option<(f32, f32, f32)> {
    let world: &World = app.world();
    let own = own_ship_state(world)?.position().horizontal();
    let vessels = &world.resource::<CoreParts>().vessels;
    vessels
        .vessel_ids()
        .into_iter()
        .filter(|id| matches!(vessels.mark_of(*id), Some(VesselMark::Enemy(_))))
        .map(|id| {
            let p = vessels.position_of(id);
            (p.east().get(), p.north().get(), vessels.depth_of(id).get())
        })
        .min_by(|a, b| {
            let da = (a.0 - own.east().get()).hypot(a.1 - own.north().get());
            let db = (b.0 - own.east().get()).hypot(b.1 - own.north().get());
            da.total_cmp(&db)
        })
}

// AC-067 / FR-030 / U-OS-06: 自艦が海底（高さ場のコライダー）に触れると、接触の出来事から SeabedCollision の失敗になる。
// 通常の下令では C-05 が目標深度を海底の手前で留めて触れないため、試験用の口 place_own_ship で海底の深さに置く
#[test]
fn own_ship_touching_the_seabed_fails_the_mission_with_seabed_collision() {
    let mut app: App = physics_app("tokyo-sagami", 1);
    // 東京湾の対戦相手の NPC は 2800 m 以上離れていて放送は届かない。置いた直後の数フレームで任務が終わるので、
    // 敵の魚雷は間に合わない
    let at = own_ship_state(app.world())
        .expect("自艦")
        .position()
        .horizontal();
    let seabed: f32 = app
        .world()
        .resource::<OceanEnvironment>()
        .seabed_depth(at)
        .get();
    let depth = Depth::new(Finite::new(seabed).expect("有限")).expect("海底の深さは 0 以上");
    let speed = Speed::new(Finite::new(5.0).expect("有限"));
    silent_fleet::testing::place_own_ship(app.world_mut(), at, depth, speed);
    for frame in 0..10 {
        app.update();
        if let Some(result) = outcome(&app) {
            assert_eq!(
                result,
                MissionOutcome::Failure {
                    cause: FailureCause::SeabedCollision
                },
                "{frame} フレーム目に海底以外の原因で終わった"
            );
            return;
        }
    }
    panic!("海底の深さに置いて 10 フレーム進めても、接触で任務が終わらなかった");
}

// AC-067 / FR-030 / U-OS-06: 対戦相手の NPC（半径 30 m の球）へ向かうと、接触で EnemyCollision の失敗になる
#[test]
fn own_ship_touching_an_opposing_npc_fails_the_mission_with_enemy_collision() {
    let mut app: App = physics_app("okinawa", 1);
    demoralize_enemies(&mut app);
    order("speed", 30.0);
    for frame in 0..MAX_FRAMES {
        // 5 フレームごとに、最も近い対戦相手の NPC の現在の位置・深度へ針路と深度を向け直す
        if frame % 5 == 0
            && let (Some(own), Some((east, north, depth))) =
                (own_ship_state(app.world()), nearest_enemy(&app))
        {
            let own_at = own.position().horizontal();
            let bearing = (east - own_at.east().get())
                .atan2(north - own_at.north().get())
                .to_degrees();
            order("heading", bearing.rem_euclid(360.0));
            order("depth", depth.max(5.0));
        }
        app.update();
        if frame % 20 == 0 {
            let n = app
                .world()
                .resource::<CoreParts>()
                .weapons
                .flying_torpedoes()
                .len();
            eprintln!("frame {frame}: flying torpedoes {n}");
        }
        if let Some(result) = outcome(&app) {
            let sides: Vec<_> = app
                .world()
                .resource::<CoreParts>()
                .weapons
                .flying_torpedoes()
                .iter()
                .map(|t| t.side())
                .collect();
            eprintln!("flying at end: {sides:?}");
            assert_eq!(
                result,
                MissionOutcome::Failure {
                    cause: FailureCause::EnemyCollision
                },
                "{frame} フレーム目に敵艦との接触以外の原因で終わった"
            );
            return;
        }
    }
    panic!("{MAX_FRAMES} フレーム進めても、対戦相手の NPC への接触で任務が終わらなかった");
}

// U-OS-06: 接触しないまま進むだけでは、任務は終わらない（接触の検出が常に真になっていないことの確認）
#[test]
fn sailing_in_open_water_does_not_end_the_mission() {
    let mut app: App = physics_app("tokyo-sagami", 3);
    order("depth", 20.0);
    order("speed", 5.0);
    for _ in 0..40 {
        app.update();
    }
    assert!(outcome(&app).is_none());
}
