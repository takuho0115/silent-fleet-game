//! 結合の確認。描画も物理もない F1〜F6 だけのアプリで、出撃から探知・追跡までを通す。
//! 海域に出撃すると、自艦のソナーが対戦相手の NPC や民間船を探知し、対戦相手の NPC が自艦を探知すると追跡へ切り替わる。
// 親の mod 宣言と同じ条件を重ねて書く。検査はファイル単位で読み、親の宣言の cfg までは辿らないため。
#![cfg(all(test, feature = "test-support"))]

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;

use super::bodies::{VesselBody, VesselEars};
use super::{Backend, build_headless_app};
use crate::acoustics::{self, Listener, SoundSource};
use crate::bridge::commands;
use crate::mission::CoreParts;
use crate::sonar;
use crate::submarine::OwnShip;
use crate::units::{AreaId, Count, Detection, Pursuit, WireJson};
use crate::vessels::{EnemyBehavior, VesselMark};

fn started(area: AreaId) -> App {
    commands::reset_inbox();
    let mut app: App = build_headless_app(Backend::WebGl2);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        100,
    )));
    commands::push_command(&WireJson::new(format!(
        r#"{{"kind":"sortie","areaId":"{}"}}"#,
        area.as_str()
    )));
    // 出撃を受けたフレームの時計は止まる。そのあと進行中になる。
    for _ in 0..3 {
        app.update();
    }
    app
}

fn run_frames(app: &mut App, frames: Count) {
    for _ in 0..frames.get() {
        app.update();
    }
}

#[test]
fn sortie_creates_sound_sources_and_enemy_listeners_for_the_area_vessels() {
    let mut app: App = started(AreaId::parse("okinawa").expect("試験の海域 ID は形式が正しい"));
    let world: &mut World = app.world_mut();
    let vessels: Count = world.resource::<CoreParts>().vessels.count();
    let bodies: Count = Count::of_len(world.query::<&VesselBody>().iter(world).count());
    let ears: Count = Count::of_len(world.query::<&VesselEars>().iter(world).count());
    // 民間船 1、水上艦 2、ヘリ 1、原潜 1。聞き手は敵艦 4 つだけが持つ。
    assert_eq!(vessels, Count::of_len(5));
    assert_eq!(bodies, Count::of_len(5));
    assert_eq!(ears, Count::of_len(4));
    let own_sources: Count = Count::of_len(
        world
            .query_filtered::<&SoundSource, With<OwnShip>>()
            .iter(world)
            .count(),
    );
    let own_listeners: Count = Count::of_len(
        world
            .query_filtered::<&Listener, With<OwnShip>>()
            .iter(world)
            .count(),
    );
    assert_eq!(
        (own_sources, own_listeners),
        (Count::of_len(1), Count::of_len(1))
    );
}

#[test]
fn own_sonar_detects_a_civilian_ship_after_sortie() {
    let mut app: App =
        started(AreaId::parse("tokyo-sagami").expect("試験の海域 ID は形式が正しい"));
    run_frames(&mut app, Count::of_len(30));
    assert!(
        !sonar::tracked_targets(app.world()).is_empty(),
        "自艦のソナーが何も探知していない"
    );
}

#[test]
fn own_sonar_detects_an_opposing_npc_after_sortie() {
    let mut app: App = started(AreaId::parse("okinawa").expect("試験の海域 ID は形式が正しい"));
    run_frames(&mut app, Count::of_len(30));
    let world: &World = app.world();
    let npc_detected: Detection =
        if acoustics::detected_pairs(world)
            .iter()
            .any(|(listener, source)| {
                world.get::<OwnShip>(*listener).is_some()
                    && world.get::<VesselBody>(*source).is_some_and(|body| {
                        world
                            .resource::<CoreParts>()
                            .vessels
                            .mark_of(body.id)
                            .and_then(VesselMark::enemy_kind)
                            .is_some()
                    })
            })
        {
            Detection::Detected
        } else {
            Detection::NotDetected
        };
    assert_eq!(
        npc_detected,
        Detection::Detected,
        "自艦のソナーが対戦相手の NPC を探知していない"
    );
    assert!(!sonar::tracked_targets(world).is_empty());
}

#[test]
fn opposing_npc_switches_to_chase_when_it_detects_the_own_ship() {
    let mut app: App = started(AreaId::parse("okinawa").expect("試験の海域 ID は形式が正しい"));
    run_frames(&mut app, Count::of_len(60));
    let vessels = &app.world().resource::<CoreParts>().vessels;
    let chasing: Pursuit = if vessels.vessel_ids().into_iter().any(|id| {
        vessels.behavior_of(id) == EnemyBehavior::Chase && vessels.chase_position_of(id).is_some()
    }) {
        Pursuit::Chasing
    } else {
        Pursuit::NotChasing
    };
    assert_eq!(
        chasing,
        Pursuit::Chasing,
        "対戦相手の NPC が自艦を探知しても追跡に切り替わっていない"
    );
}

#[test]
fn sources_follow_the_vessel_positions_every_frame() {
    let mut app: App =
        started(AreaId::parse("tokyo-sagami").expect("試験の海域 ID は形式が正しい"));
    let positions = |app: &mut App| -> Vec<Vec3> {
        let world: &mut World = app.world_mut();
        world
            .query::<(&VesselBody, &Transform)>()
            .iter(world)
            .map(|(_, t)| t.translation)
            .collect()
    };
    let before: Vec<Vec3> = positions(&mut app);
    run_frames(&mut app, Count::of_len(50));
    let after: Vec<Vec3> = positions(&mut app);
    assert_eq!(before.len(), after.len());
    assert_ne!(before, after, "艦艇が進んでも音源の位置が動いていない");
}

#[test]
fn vessel_bodies_get_a_look_child_when_asset_stores_exist() {
    commands::reset_inbox();
    let mut app: App = build_headless_app(Backend::WebGl2);
    app.init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<StandardMaterial>>();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        100,
    )));
    commands::push_command(&WireJson::new(
        r#"{"kind":"sortie","areaId":"okinawa"}"#.to_owned(),
    ));
    for _ in 0..3 {
        app.update();
    }
    let world: &mut World = app.world_mut();
    let bodies: Vec<Entity> = world
        .query_filtered::<Entity, With<VesselBody>>()
        .iter(world)
        .collect();
    assert_eq!(bodies.len(), 5);
    for body in bodies {
        let children: Count = Count::of_len(world.get::<Children>(body).map_or(0, |c| c.len()));
        assert_eq!(children, Count::of_len(1), "艦艇の実体に外観が 1 つ付く");
    }
}
