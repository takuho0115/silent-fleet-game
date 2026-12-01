//! C-04 音響伝搬。音源の雑音が聞き手に届いて探知になるかを判定する。自艦と敵艦を区別しない。
//! 出典: `docs/detailed-design/acoustics-sonar.md` 2.1。

mod evaluate;
pub mod noise;
#[cfg(feature = "test-support")]
pub mod testing;
mod values;

use std::collections::HashMap;

use bevy::prelude::*;

use crate::ocean::OceanEnvironment;
use crate::units::{
    Baffle, Bearing, Distance, EchoReturn, Finite, Heading, MaskerRole, Masking, MetersPerSecond,
    MissionClock, Position, Seconds, Speed, UnitFraction,
};
use evaluate::{BaffleMargin, Geometry, baffle_relation, geometry, layer_relation};

pub use evaluate::evaluate_detection;
pub use noise::{NavigationMode, own_radiated_noise};
pub use values::{
    BaffleHalfAngle, BaffleRelation, DetectionBreakdown, DetectionEvent, DetectionState,
    DetectionThreshold, DetectionVerdict, EchoCandidate, Environment, LayerRelation, Listener,
    ListenerPreset, Masker, NotDetectedReason, Observation, RearBaffle, SignalLevel, SoundSource,
    SourceKind, Thermocline,
};

/// アクティブソナーの届く距離（m）。
const ACTIVE_RANGE: Distance = Distance::from_const(3000.0);
/// 層を挟むときに届く距離が縮む割合の上限（強さ 1 のとき）。
const ACTIVE_LAYER_SHRINK: UnitFraction = UnitFraction::from_const(0.5);
/// 動いたとみなす最小の水平移動（m）。止まっている音源の針路を決めない。
const MIN_MOVE_M: Distance = Distance::from_const(0.01);

/// 組ごとの状態（`PairState`）と、その直近の判定の内訳。
#[derive(Debug, Clone, Copy)]
struct PairState {
    detection: DetectionState,
    in_baffle: Baffle,
    masked: Masking,
    breakdown: DetectionBreakdown,
}

/// 準備で空に作る入れ物。片付けで消える。
#[derive(Resource, Debug, Default)]
pub struct PairStates {
    pairs: HashMap<(Entity, Entity), PairState>,
    /// 直近の判定での音源の位置。
    previous_positions: HashMap<Entity, Position>,
    /// 1 つ前の判定での音源の位置。Q-02 の針路と速力は、この位置から今の位置への動きで求める
    /// （`previous_positions` は判定のたびに今の位置で上書きされ、判定のあとに読むと動きが 0 になるため）。
    earlier_positions: HashMap<Entity, Position>,
}

/// C-03 から毎フレーム 1 回引いた層。海洋環境が無いときは、直前に置かれた値を使う（層の情報が無い海域は `None`）。
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct HeldThermocline(pub Option<Thermocline>);

/// 準備。`PairState` の入れ物を空で作る。海域定義の個別の値は使わない。
pub fn prepare(world: &mut World) {
    teardown(world);
    world.insert_resource(PairStates::default());
    world.insert_resource(HeldThermocline::default());
}

/// 片付け。組の状態と音源ごとの前回位置を消す。部品そのものは各コンポーネントが片付ける。
pub fn teardown(world: &mut World) {
    world.remove_resource::<PairStates>();
    world.remove_resource::<HeldThermocline>();
}

/// `Transform` から求めた位置。深度は下が正で、水面より上は 0 に丸める。
fn position_of(transform: &Transform) -> Option<Position> {
    let east = Finite::new(transform.translation.x).ok()?;
    let north = Finite::new(-transform.translation.z).ok()?;
    let depth =
        crate::units::Depth::new(Finite::new((-transform.translation.y).max(0.0)).ok()?).ok()?;
    Some(Position::new(
        crate::units::HorizontalPosition::new(east, north),
        depth,
    ))
}

fn heading_of(transform: &Transform) -> Option<Heading> {
    let forward = transform.forward().as_vec3();
    Some(Heading::wrap(
        Finite::new(forward.x.atan2(-forward.z).to_degrees()).ok()?,
    ))
}

struct ListenerView {
    entity: Entity,
    listener: Listener,
}

struct SourceView {
    entity: Entity,
    source: SoundSource,
}

fn collect_listeners(world: &mut World) -> Vec<ListenerView> {
    let mut query = world.query::<(Entity, &Listener, Option<&Transform>, Option<&RearBaffle>)>();
    query
        .iter(world)
        .filter_map(|(entity, component, transform, rear)| {
            let transform = transform?;
            let mut listener = *component;
            listener.position = position_of(transform)?;
            listener.heading = heading_of(transform)?;
            if let Some(rear) = rear {
                listener.rear = Some(*rear);
            }
            Some(ListenerView { entity, listener })
        })
        .collect()
}

fn collect_sources(world: &mut World) -> Vec<SourceView> {
    let mut query = world.query::<(Entity, &SoundSource, Option<&Transform>)>();
    query
        .iter(world)
        .filter_map(|(entity, component, transform)| {
            let mut source = *component;
            source.position = position_of(transform?)?;
            Some(SourceView { entity, source })
        })
        .collect()
}

fn current_thermocline(world: &mut World) -> Option<Thermocline> {
    if let Some(ocean) = world.get_resource::<OceanEnvironment>() {
        let layer = ocean.thermocline();
        let held = Some(Thermocline::new(layer.depth(), layer.strength()));
        world.insert_resource(HeldThermocline(held));
        return held;
    }
    world
        .get_resource::<HeldThermocline>()
        .and_then(|held| held.0)
}

fn maskers_for(sources: &[SourceView], target: Entity) -> Vec<Masker> {
    sources
        .iter()
        .filter(|view| {
            view.entity != target && view.source.kind.masker_role() == MaskerRole::Masker
        })
        .map(|view| Masker::new(view.source.position, view.source.noise))
        .collect()
}

/// 死角の中にいるかの状態（`BaffleRelation::Inside` のとき `InBaffle`）。
fn baffle_state(relation: BaffleRelation) -> Baffle {
    if relation == BaffleRelation::Inside {
        Baffle::InBaffle
    } else {
        Baffle::Open
    }
}

fn seconds_to_kt(distance: Distance, seconds: Seconds) -> Option<Speed> {
    if seconds.get() <= 0.0 {
        return None;
    }
    let metres_per_second = MetersPerSecond::new(Finite::new(distance.get() / seconds.get()).ok()?);
    Some(metres_per_second.to_speed())
}

/// S-01 `detection_system` の本体。「進む」フレームだけ全組を判定し、状態が変わった組の出来事を返す。
/// 出来事は `Messages<DetectionEvent>` があればそこへも書く。
pub fn run_detection(world: &mut World, clock: MissionClock) -> Vec<DetectionEvent> {
    let MissionClock::Running(_) = clock else {
        return Vec::new();
    };
    if !world.contains_resource::<PairStates>() {
        world.insert_resource(PairStates::default());
    }

    let thermocline = current_thermocline(world);
    let listeners = collect_listeners(world);
    let sources = collect_sources(world);
    let mut states = world.remove_resource::<PairStates>().unwrap_or_default();
    let mut events: Vec<DetectionEvent> = Vec::new();

    for source_view in &sources {
        let maskers = maskers_for(&sources, source_view.entity);
        for listener_view in &listeners {
            if listener_view.entity == source_view.entity {
                continue;
            }
            let key = (listener_view.entity, source_view.entity);
            let previous = states.pairs.get(&key).copied();
            let detection = previous.map_or(DetectionState::NotDetected, |p| p.detection);
            let environment = Environment::new(thermocline, maskers.clone(), detection);
            let breakdown =
                evaluate_detection(&listener_view.listener, &source_view.source, &environment);

            let geo = geometry(listener_view.listener.position, source_view.source.position);
            let was_in_baffle: Baffle = previous.map_or(Baffle::Open, |p| p.in_baffle);
            let in_baffle: Baffle = if was_in_baffle == Baffle::InBaffle {
                baffle_state(baffle_relation(
                    &listener_view.listener,
                    geo,
                    BaffleMargin::Widened,
                ))
            } else {
                baffle_state(breakdown.baffle)
            };
            let masked: Masking = breakdown.masking;
            let was_masked: Masking = previous.map_or(Masking::Clear, |p| p.masked);
            let now = if breakdown.verdict == DetectionVerdict::Detected {
                DetectionState::Detected
            } else {
                DetectionState::NotDetected
            };

            let (listener, source) = (listener_view.entity, source_view.entity);
            if now == DetectionState::Detected && detection == DetectionState::NotDetected {
                if let Some(bearing) = geo.and_then(|g| g.bearing) {
                    events.push(DetectionEvent::SourceDetected {
                        listener,
                        source,
                        bearing,
                    });
                } else if let Ok(zero) = Finite::new(0.0) {
                    // 距離 0 では方位が定まらない。北として出す。
                    events.push(DetectionEvent::SourceDetected {
                        listener,
                        source,
                        bearing: Bearing::wrap(zero),
                    });
                }
            } else if now == DetectionState::NotDetected && detection == DetectionState::Detected {
                events.push(DetectionEvent::SourceLost { listener, source });
            }
            if in_baffle == Baffle::InBaffle && was_in_baffle == Baffle::Open {
                events.push(DetectionEvent::SourceEnteredBaffle { listener, source });
            } else if in_baffle == Baffle::Open && was_in_baffle == Baffle::InBaffle {
                events.push(DetectionEvent::SourceLeftBaffle { listener, source });
            }
            if masked == Masking::Masked && was_masked == Masking::Clear {
                events.push(DetectionEvent::SourceMasked { listener, source });
            } else if masked == Masking::Clear && was_masked == Masking::Masked {
                events.push(DetectionEvent::SourceUnmasked { listener, source });
            }

            states.pairs.insert(
                key,
                PairState {
                    detection: now,
                    in_baffle,
                    masked,
                    breakdown,
                },
            );
        }
    }

    states
        .pairs
        .retain(|(l, s), _| world.get_entity(*l).is_ok() && world.get_entity(*s).is_ok());
    states.earlier_positions = std::mem::take(&mut states.previous_positions);
    for view in &sources {
        states
            .previous_positions
            .insert(view.entity, view.source.position);
    }
    states
        .previous_positions
        .retain(|e, _| world.get_entity(*e).is_ok());
    world.insert_resource(states);

    if let Some(mut messages) = world.get_resource_mut::<Messages<DetectionEvent>>() {
        messages.write_batch(events.iter().copied());
    }
    events
}

/// Q-01 直近の判定の内訳。組が無ければ `None`。
pub fn breakdown(world: &World, listener: Entity, source: Entity) -> Option<DetectionBreakdown> {
    world
        .get_resource::<PairStates>()?
        .pairs
        .get(&(listener, source))
        .map(|p| p.breakdown)
}

/// Q-02 真の方位・距離と、前回の判定位置からの針路・速力。C-07 だけが使う。
/// 針路と速力は、前回位置が無い最初の判定では `None`。
pub fn observe(
    world: &World,
    listener: Entity,
    source: Entity,
    elapsed: Seconds,
) -> Option<Observation> {
    let from = position_of(world.get::<Transform>(listener)?)?;
    let source_component = world.get::<SoundSource>(source)?;
    let to = position_of(world.get::<Transform>(source)?)?;
    world.get::<Listener>(listener)?;
    let geo: Geometry = geometry(from, to)?;
    let bearing: Bearing = geo
        .bearing
        .or_else(|| Finite::new(0.0).ok().map(Bearing::wrap))?;
    let (course, speed) = match world
        .get_resource::<PairStates>()
        .and_then(|s| s.earlier_positions.get(&source))
    {
        Some(before) => {
            let moved = geometry(*before, to);
            let course = moved
                .filter(|m| m.horizontal.get() > MIN_MOVE_M.get())
                .and_then(|m| m.bearing)
                .and_then(|b| Finite::new(b.get()).ok())
                .map(Heading::wrap);
            let speed = moved.and_then(|m| seconds_to_kt(m.distance, elapsed));
            (course, speed)
        }
        None => (None, None),
    };
    Some(Observation {
        bearing,
        distance: geo.distance,
        course,
        speed,
        kind: source_component.kind,
    })
}

/// Q-03 能動の反響の候補。死角は適用しない。入力が無ければ空。
pub fn active_echo_candidates(world: &mut World, listener: Entity) -> Vec<EchoCandidate> {
    let Some(from) = world.get::<Transform>(listener).and_then(position_of) else {
        return Vec::new();
    };
    if world.get::<Listener>(listener).is_none() {
        return Vec::new();
    }
    let thermocline = current_thermocline(world);
    collect_sources(world)
        .into_iter()
        .filter(|view| {
            view.entity != listener && view.source.kind.returns_echo() == EchoReturn::Returns
        })
        .filter_map(|view| {
            let geo = geometry(from, view.source.position)?;
            let limit = match layer_relation(thermocline, from, view.source.position) {
                LayerRelation::Separated => {
                    let strength = thermocline.map_or(0.0, |t| t.strength().get());
                    ACTIVE_RANGE.get() * (1.0 - ACTIVE_LAYER_SHRINK.get() * strength)
                }
                LayerRelation::SameSide => ACTIVE_RANGE.get(),
            };
            if geo.distance.get() > limit {
                return None;
            }
            Some(EchoCandidate {
                source: view.entity,
                bearing: geo
                    .bearing
                    .or_else(|| Finite::new(0.0).ok().map(Bearing::wrap))?,
                distance: geo.distance,
                kind: view.source.kind,
            })
        })
        .collect()
}

/// いま探知中の（聞き手, 音源）の組。C-19 が、敵艦の追跡の位置を探知のあいだ更新し続けるために読む。
pub fn detected_pairs(world: &World) -> Vec<(Entity, Entity)> {
    world
        .get_resource::<PairStates>()
        .map_or_else(Vec::new, |states| {
            states
                .pairs
                .iter()
                .filter(|(_, p)| p.detection == DetectionState::Detected)
                .map(|(key, _)| *key)
                .collect()
        })
}

/// Q-04 その音源を死角の中に置いている聞き手。
pub fn listeners_with_baffle_containing(world: &World, source: Entity) -> Vec<Entity> {
    let Some(states) = world.get_resource::<PairStates>() else {
        return Vec::new();
    };
    states
        .pairs
        .iter()
        .filter(|((_, s), p)| *s == source && p.in_baffle == Baffle::InBaffle)
        .map(|((l, _), _)| *l)
        .collect()
}
