//! C-19 艦艇の実体化。C-06 は実体を持たない状態だけの部品なので、対戦相手の NPC・民間船・氷山の音源と、
//! 対戦相手の NPC の聞き手を、ここで実体にして C-04 に見せる（`acoustics-sonar.md` 2.1、`vessels-weapons.md` 2.1.6）。
//!
//! 音源の実体と聞き手の実体は分ける。位置と向きは実体の `Transform` が正で、水上艦の聞き手は水面下 5 m、
//! 対潜ヘリの聞き手は 60 m に置くため、雑音を出す位置（艦の深度）と同じ `Transform` にはできない。
//! 実体は C-06 の `generation` が変わったとき（出撃・再挑戦・片付け）に作り直し、そのほかのフレームでは位置・向き・雑音だけを写す。

use bevy::ecs::world::CommandQueue;
use bevy::prelude::*;
use bevy_rapier3d::prelude::{Collider, RigidBody};

use super::visibility;
use crate::acoustics::{
    self, BaffleHalfAngle, Listener, ListenerPreset, RearBaffle, SoundSource, SourceKind,
};
use crate::effects::EffectSettings;
use crate::effects::vessel_look::{VesselLook, spawn_vessel_visual, spawn_vessel_visual_textured};
use crate::mission::CoreParts;
use crate::situation::EnemyShip;
use crate::submarine::OwnShip;
use crate::surface_tex::DetailLevel;
use crate::units::{
    Count, Depth, Distance, Finite, Freshness, Gate, Generation, Heading, HorizontalPosition,
    NoiseLevel, Position, VesselId,
};
use crate::vessels::{ListenerKind, VesselMark, Vessels};

/// 敵原潜の死角の半角（度）。設計値は `acoustics-sonar.md` 5 章の表。`BaffleHalfAngle` の生成を通す。
const SUBMARINE_REAR_HALF_ANGLE: Finite = Finite::from_const(30.0);
/// 敵原潜の死角の最大距離（m）。
const SUBMARINE_REAR_MAX_DISTANCE: Distance = Distance::from_const(1500.0);
/// 敵艦の接触の判定に使う球の半径（m）。
const ENEMY_CONTACT_RADIUS: Distance = Distance::from_const(30.0);

/// 聞き手の種類ごとの既定の感度（宣言順の添字で引く）。
const PRESETS: [ListenerPreset; 3] = [
    ListenerPreset::EnemySurfaceShip,
    ListenerPreset::EnemyHelicopter,
    ListenerPreset::EnemySubmarine,
];

/// 艦艇の音源の実体の印。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct VesselBody {
    pub id: VesselId,
}

/// 敵艦の聞き手の実体の印。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct VesselEars {
    pub id: VesselId,
}

/// 作った実体の控え。
#[derive(Resource, Debug, Default)]
pub struct VesselBodies {
    generation: Option<Generation>,
    spawned: Vec<Entity>,
}

struct Snapshot {
    id: VesselId,
    mark: VesselMark,
    at: Position,
    heading: Heading,
    noise: NoiseLevel,
    ears: Option<(ListenerKind, Depth)>,
}

fn snapshots(vessels: &Vessels) -> Vec<Snapshot> {
    vessels
        .vessel_ids()
        .into_iter()
        .filter_map(|id| {
            let mark: VesselMark = vessels.mark_of(id)?;
            Some(Snapshot {
                id,
                mark,
                at: Position::new(vessels.position_of(id), vessels.depth_of(id)),
                heading: vessels.heading_of(id),
                noise: vessels.noise_of(id),
                ears: vessels
                    .listener_of(id)
                    .map(|listener| (listener.kind(), listener.depth())),
            })
        })
        .collect()
}

/// 印の宣言順の添字で引く、音源の種類。自艦は音源の種類を持たないので `None`。
const SOURCE_KIND_TABLE: [Option<SourceKind>; 6] = [
    Some(SourceKind::SurfaceShip),
    Some(SourceKind::Helicopter),
    Some(SourceKind::Submarine),
    Some(SourceKind::MerchantShip),
    Some(SourceKind::Iceberg),
    None,
];

fn source_kind(mark: VesselMark) -> Option<SourceKind> {
    SOURCE_KIND_TABLE[mark as usize]
}

/// エンジンの座標（x = 東、y = −深度、z = −北）に置いた姿勢。自艦の `Transform` と同じ向きの約束。
fn transform_at(at: HorizontalPosition, depth: Depth, heading: Heading) -> Transform {
    Transform::from_xyz(at.east().get(), -depth.get(), -at.north().get())
        .with_rotation(Quat::from_rotation_y(-heading.get().to_radians()))
}

fn submarine_rear() -> Option<RearBaffle> {
    let angle: BaffleHalfAngle = BaffleHalfAngle::new(SUBMARINE_REAR_HALF_ANGLE).ok()?;
    Some(RearBaffle::new(angle, SUBMARINE_REAR_MAX_DISTANCE))
}

fn no_rear_baffle() -> Option<RearBaffle> {
    None
}

/// 聞き手の種類ごとの後方の死角（宣言順の添字で引く。敵原潜の聞き手だけが持つ）。
const REAR_BAFFLE_RULES: [fn() -> Option<RearBaffle>; 3] =
    [no_rear_baffle, no_rear_baffle, submarine_rear];

/// 外観を子として付ける。メッシュと材質の置き場が無い組み立て（描画なしの結合試験）では付けない。
fn attach_look(world: &mut World, body: Entity, look: VesselLook) {
    let asset_stores: Option<()> = world
        .get_resource::<Assets<Mesh>>()
        .map(|_| ())
        .and_then(|()| world.get_resource::<Assets<StandardMaterial>>().map(|_| ()));
    asset_stores.into_iter().for_each(|()| {
        let detail: DetailLevel = DetailLevel::from_quality(
            world
                .get_resource::<EffectSettings>()
                .copied()
                .unwrap_or_default()
                .quality,
        );
        let images_present: Option<()> = world.get_resource::<Assets<Image>>().map(|_| ());
        let visual: Entity =
            world.resource_scope(|world: &mut World, mut meshes: Mut<Assets<Mesh>>| {
                world.resource_scope(
                    |world: &mut World, mut materials: Mut<Assets<StandardMaterial>>| {
                        let mut queue: CommandQueue = CommandQueue::default();
                        let visual: Entity = images_present
                            .map(|()| {
                                world.resource_scope(
                                    |world: &mut World, mut images: Mut<Assets<Image>>| {
                                        let mut commands: Commands =
                                            Commands::new(&mut queue, world);
                                        spawn_vessel_visual_textured(
                                            &mut commands,
                                            &mut meshes,
                                            &mut materials,
                                            Some((&mut images, detail)),
                                            look,
                                        )
                                    },
                                )
                            })
                            .unwrap_or_else(|| {
                                let mut commands: Commands = Commands::new(&mut queue, world);
                                spawn_vessel_visual(
                                    &mut commands,
                                    &mut meshes,
                                    &mut materials,
                                    look,
                                )
                            });
                        queue.apply(world);
                        visual
                    },
                )
            });
        world
            .entity_mut(body)
            .insert(Visibility::default())
            .add_child(visual);
    });
}

fn spawn_all(world: &mut World, snapshots: &[Snapshot]) -> Vec<Entity> {
    let mut spawned: Vec<Entity> = Vec::new();
    for snap in snapshots {
        source_kind(snap.mark).into_iter().for_each(|kind| {
            let mut body = world.spawn((
                VesselBody { id: snap.id },
                SoundSource::new(kind, snap.at, snap.noise),
                transform_at(snap.at.horizontal(), snap.at.depth(), snap.heading),
            ));
            snap.mark.enemy_kind().into_iter().for_each(|_| {
                // 自艦との接触の検出に使う。位置は C-06 が進め、`Transform` へ写す。
                body.insert((
                    EnemyShip,
                    RigidBody::Fixed,
                    Collider::ball(ENEMY_CONTACT_RADIUS.get()),
                ));
            });
            let body_id: Entity = body.id();
            spawned.push(body_id);
            visibility::look_of(snap.mark)
                .into_iter()
                .for_each(|look| attach_look(world, body_id, look));
        });
        snap.ears.into_iter().for_each(|(kind, depth)| {
            let at: Position = Position::new(snap.at.horizontal(), depth);
            let rear: Option<RearBaffle> = REAR_BAFFLE_RULES[kind as usize]();
            let mut ears = world.spawn((
                VesselEars { id: snap.id },
                EnemyShip,
                Listener::new(PRESETS[kind as usize], at, snap.heading, rear),
                transform_at(at.horizontal(), depth, snap.heading),
            ));
            rear.into_iter().for_each(|rear| {
                ears.insert(rear);
            });
            spawned.push(ears.id());
        });
    }
    spawned
}

/// C-06 の状態を実体へ写す。実体が古ければ（世代が変わっていれば）作り直す。F3 の頭で毎フレーム呼ぶ。
pub fn sync(world: &mut World) {
    let (generation, snapshots): (Generation, Vec<Snapshot>) = {
        let parts = world.resource::<CoreParts>();
        (parts.vessels.generation(), snapshots(&parts.vessels))
    };
    let current: Freshness = world
        .get_resource::<VesselBodies>()
        .and_then(|bodies| bodies.generation.filter(|held| *held == generation))
        .map_or(Freshness::Stale, |_| Freshness::Current);
    // 作り直すのは古いときだけ。写すのは今のときだけ。
    let stale: Option<()> = current.gate();
    let fresh: Option<()> = current.other();
    stale.into_iter().for_each(|()| {
        let old: Vec<Entity> = world
            .get_resource::<VesselBodies>()
            .map_or_else(Vec::new, |b| b.spawned.clone());
        for entity in old {
            let _ = world.despawn(entity);
        }
        let spawned: Vec<Entity> = spawn_all(world, &snapshots);
        world.insert_resource(VesselBodies {
            generation: Some(generation),
            spawned,
        });
    });
    fresh.into_iter().for_each(|()| {
        let mut bodies = world.query::<(&VesselBody, &mut Transform, &mut SoundSource)>();
        for (body, mut transform, mut source) in bodies.iter_mut(world) {
            snapshots
                .iter()
                .find(|s| s.id == body.id)
                .into_iter()
                .for_each(|snap| {
                    *transform = transform_at(snap.at.horizontal(), snap.at.depth(), snap.heading);
                    source.set_noise(snap.noise);
                });
        }
        let mut ears = world.query::<(&VesselEars, &mut Transform)>();
        for (ear, mut transform) in ears.iter_mut(world) {
            snapshots
                .iter()
                .find(|s| s.id == ear.id)
                .into_iter()
                .for_each(|snap| {
                    snap.ears.into_iter().for_each(|(_, depth)| {
                        *transform = transform_at(snap.at.horizontal(), depth, snap.heading);
                    });
                });
        }
    });
}

/// 探知中の組のうち、聞き手が敵艦で音源が自艦のものを、C-06 へ渡す。
/// 出来事（探知の瞬間）だけでなく探知のあいだ毎フレーム渡す。追跡の位置を更新し、追跡をあきらめる時計を戻すため。
pub fn route_detections(world: &mut World, own_at: Option<HorizontalPosition>) {
    own_at.into_iter().for_each(|own_at| {
        let hits: Vec<VesselId> = acoustics::detected_pairs(world)
            .into_iter()
            .filter_map(|(listener, source)| world.get::<OwnShip>(source).map(|_| listener))
            .filter_map(|listener| world.get::<VesselEars>(listener).map(|ears| ears.id))
            .collect();
        // 探知が無ければ何もしない。
        Count::of_len(hits.len())
            .occupancy()
            .into_present()
            .into_iter()
            .for_each(|()| {
                let mut parts = world.resource_mut::<CoreParts>();
                for id in &hits {
                    let _ = parts.vessels.on_detection(*id, own_at, VesselMark::OwnShip);
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // 聞き手の種類ごとの表と、期待する値を網羅の match で別に書いたもの（2.1 の「値 → 期待する行」）。
    #[test]
    fn listener_kind_rows_match_the_expected_values() {
        for kind in [
            ListenerKind::HullSonar,
            ListenerKind::DippingSonar,
            ListenerKind::BowSonar,
        ] {
            let (preset, rear): (ListenerPreset, bool) = match kind {
                ListenerKind::HullSonar => (ListenerPreset::EnemySurfaceShip, false),
                ListenerKind::DippingSonar => (ListenerPreset::EnemyHelicopter, false),
                ListenerKind::BowSonar => (ListenerPreset::EnemySubmarine, true),
            };
            assert_eq!(PRESETS[kind as usize], preset, "{kind:?}");
            assert_eq!(
                REAR_BAFFLE_RULES[kind as usize]().is_some(),
                rear,
                "{kind:?}"
            );
        }
    }

    // AC-branching-01 BR-01: 音源の種類の表は、印の宣言順の添字と同じ長さ。値ごとの期待する行は網羅の match で書く
    #[test]
    fn source_kind_table_has_one_row_per_mark_in_declaration_order() {
        assert_eq!(VesselMark::ALL.len(), SOURCE_KIND_TABLE.len());
        for (index, mark) in VesselMark::ALL.into_iter().enumerate() {
            assert_eq!(mark as usize, index);
        }
    }

    #[test]
    fn source_kind_table_row_matches_each_mark() {
        for mark in VesselMark::ALL {
            let expected: Option<SourceKind> = match mark {
                VesselMark::EnemySurfaceShip => Some(SourceKind::SurfaceShip),
                VesselMark::EnemyHelicopter => Some(SourceKind::Helicopter),
                VesselMark::EnemySubmarine => Some(SourceKind::Submarine),
                VesselMark::MerchantShip => Some(SourceKind::MerchantShip),
                VesselMark::Iceberg => Some(SourceKind::Iceberg),
                VesselMark::OwnShip => None,
            };
            assert_eq!(source_kind(mark), expected, "{mark:?}");
        }
    }

    #[test]
    fn listener_kind_table_has_one_row_per_kind() {
        assert_eq!(PRESETS.len(), 3);
        assert_eq!(REAR_BAFFLE_RULES.len(), 3);
    }
}
