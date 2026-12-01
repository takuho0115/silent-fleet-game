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
    Baffle, Bearing, Distance, Finite, Gate, Heading, Masking, MetersPerSecond, MissionClock,
    Position, Seconds, Speed, UnitFraction,
};
use evaluate::{
    BaffleMargin, Geometry, baffle_relation, evaluate_with_state, geometry, layer_relation,
};

pub use evaluate::evaluate_detection;
pub use noise::{NavigationMode, own_radiated_noise};
pub use values::{
    BaffleHalfAngle, BaffleRelation, DetectionBreakdown, DetectionFact, DetectionReceiver,
    DetectionState, DetectionThreshold, DetectionVerdict, EchoCandidate, Environment,
    LayerRelation, Listener, ListenerPreset, Masker, NotDetectedReason, Observation, RearBaffle,
    SignalLevel, SoundSource, SourceDetected, SourceEnteredBaffle, SourceKind, SourceLeftBaffle,
    SourceLost, SourceMasked, SourceUnmasked, Thermocline,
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

/// 前と今の状態の変わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Stayed,
    Began,
    Ended,
}

/// 行は前の状態、列は今の状態。`Detected`・`InBaffle`・`Masked` は宣言の先頭（添字 0）にある。
const EDGES: [[Edge; 2]; 2] = [[Edge::Stayed, Edge::Ended], [Edge::Began, Edge::Stayed]];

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
            listener.rear = rear.copied().or(listener.rear);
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
    let fresh = world.get_resource::<OceanEnvironment>().map(|ocean| {
        let layer = ocean.thermocline();
        Thermocline::new(layer.depth(), layer.strength())
    });
    fresh
        .inspect(|held| world.insert_resource(HeldThermocline(Some(*held))))
        .or_else(|| {
            world
                .get_resource::<HeldThermocline>()
                .and_then(|held| held.0)
        })
}

fn maskers_for(sources: &[SourceView], target: Entity) -> Vec<Masker> {
    sources
        .iter()
        .filter(|view| view.entity != target)
        .filter_map(|view| {
            [
                Some(Masker::new(view.source.position, view.source.noise)),
                None,
            ][view.source.kind.masker_role() as usize]
        })
        .collect()
}

/// 死角の中にいるかの状態（`BaffleRelation::Inside` のとき `InBaffle`）。
fn baffle_state(relation: BaffleRelation) -> Baffle {
    relation
        .inside()
        .map_or(Baffle::Open, |()| Baffle::InBaffle)
}

fn seconds_to_kt(distance: Distance, seconds: Seconds) -> Option<Speed> {
    if seconds.get() <= 0.0 {
        return None;
    }
    let metres_per_second = MetersPerSecond::new(Finite::new(distance.get() / seconds.get()).ok()?);
    Some(metres_per_second.to_speed())
}

/// S-01 `detection_system` の本体。「進む」フレームだけ全組を判定し、状態が変わった組の出来事を返す。
pub fn run_detection(world: &mut World, clock: MissionClock) -> Vec<Box<dyn DetectionFact>> {
    clock
        .running()
        .map_or_else(Vec::new, |_| detect_while_running(world))
}

/// 時計が進んでいるフレームの探知。止まっているときは呼ばれない。
fn detect_while_running(world: &mut World) -> Vec<Box<dyn DetectionFact>> {
    world.get_resource_or_init::<PairStates>();

    let thermocline = current_thermocline(world);
    let listeners = collect_listeners(world);
    let sources = collect_sources(world);
    let mut states = world.remove_resource::<PairStates>().unwrap_or_default();
    let mut events: Vec<Box<dyn DetectionFact>> = Vec::new();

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
            let (breakdown, now) =
                evaluate_with_state(&listener_view.listener, &source_view.source, &environment);

            let geo = geometry(listener_view.listener.position, source_view.source.position);
            let was_in_baffle: Baffle = previous.map_or(Baffle::Open, |p| p.in_baffle);
            // 死角の中にいたときは、出入りの履歴の余裕（広げた側）で見る。
            let relation_now = [
                baffle_relation(&listener_view.listener, geo, BaffleMargin::Widened),
                breakdown.baffle,
            ][was_in_baffle as usize];
            let in_baffle: Baffle = baffle_state(relation_now);
            let masked: Masking = breakdown.masking;
            let was_masked: Masking = previous.map_or(Masking::Clear, |p| p.masked);

            let (listener, source) = (listener_view.entity, source_view.entity);
            // 距離 0 では方位が定まらない。北として出す。
            let bearing = geo
                .and_then(|g| g.bearing)
                .or_else(|| Finite::new(0.0).ok().map(Bearing::wrap));
            let detected: Option<Box<dyn DetectionFact>> =
                bearing.map(|bearing| -> Box<dyn DetectionFact> {
                    Box::new(SourceDetected {
                        listener,
                        source,
                        bearing,
                    })
                });
            let lost: Box<dyn DetectionFact> = Box::new(SourceLost { listener, source });
            events.extend(
                [None, detected, Some(lost)]
                    .into_iter()
                    .nth(EDGES[detection as usize][now as usize] as usize)
                    .flatten(),
            );

            let entered: Box<dyn DetectionFact> =
                Box::new(SourceEnteredBaffle { listener, source });
            let left: Box<dyn DetectionFact> = Box::new(SourceLeftBaffle { listener, source });
            events.extend(
                [None, Some(entered), Some(left)]
                    .into_iter()
                    .nth(EDGES[was_in_baffle as usize][in_baffle as usize] as usize)
                    .flatten(),
            );

            let masked_event: Box<dyn DetectionFact> = Box::new(SourceMasked { listener, source });
            let unmasked_event: Box<dyn DetectionFact> =
                Box::new(SourceUnmasked { listener, source });
            events.extend(
                [None, Some(masked_event), Some(unmasked_event)]
                    .into_iter()
                    .nth(EDGES[was_masked as usize][masked as usize] as usize)
                    .flatten(),
            );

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

    states.pairs = std::mem::take(&mut states.pairs)
        .into_iter()
        .filter_map(|((l, s), state)| {
            world.get_entity(l).ok()?;
            world.get_entity(s).ok()?;
            Some(((l, s), state))
        })
        .collect();
    states.earlier_positions = std::mem::take(&mut states.previous_positions);
    for view in &sources {
        states
            .previous_positions
            .insert(view.entity, view.source.position);
    }
    states.previous_positions = std::mem::take(&mut states.previous_positions)
        .into_iter()
        .filter_map(|(e, position)| world.get_entity(e).ok().map(|_| (e, position)))
        .collect();
    world.insert_resource(states);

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
    let (course, speed) = world
        .get_resource::<PairStates>()
        .and_then(|s| s.earlier_positions.get(&source))
        .map_or((None, None), |before| {
            let moved = geometry(*before, to);
            let course = moved
                .filter(|m| m.horizontal.get() > MIN_MOVE_M.get())
                .and_then(|m| m.bearing)
                .and_then(|b| Finite::new(b.get()).ok())
                .map(Heading::wrap);
            let speed = moved.and_then(|m| seconds_to_kt(m.distance, elapsed));
            (course, speed)
        });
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
    echo_candidates_from(world, listener).unwrap_or_default()
}

fn echo_candidates_from(world: &mut World, listener: Entity) -> Option<Vec<EchoCandidate>> {
    let from = world.get::<Transform>(listener).and_then(position_of)?;
    world.get::<Listener>(listener)?;
    let thermocline = current_thermocline(world);
    Some(
        collect_sources(world)
            .into_iter()
            .filter(|view| view.entity != listener)
            .filter_map(|view| {
                view.source.kind.returns_echo().gate()?;
                let geo = geometry(from, view.source.position)?;
                let limit = [
                    ACTIVE_RANGE.get(),
                    ACTIVE_RANGE.get()
                        * (1.0
                            - ACTIVE_LAYER_SHRINK.get()
                                * thermocline.map_or(0.0, |t| t.strength().get())),
                ][layer_relation(thermocline, from, view.source.position) as usize];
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
            .collect(),
    )
}

/// いま探知中の（聞き手, 音源）の組。C-19 が、敵艦の追跡の位置を探知のあいだ更新し続けるために読む。
pub fn detected_pairs(world: &World) -> Vec<(Entity, Entity)> {
    world
        .get_resource::<PairStates>()
        .map_or_else(Vec::new, |states| {
            states
                .pairs
                .iter()
                .filter_map(|(key, p)| [Some(*key), None][p.detection as usize])
                .collect()
        })
}

/// Q-04 その音源を死角の中に置いている聞き手。
pub fn listeners_with_baffle_containing(world: &World, source: Entity) -> Vec<Entity> {
    world
        .get_resource::<PairStates>()
        .map_or_else(Vec::new, |states| {
            states
                .pairs
                .iter()
                .filter(|((_, s), _)| *s == source)
                .filter_map(|((l, _), p)| [Some(*l), None][p.in_baffle as usize])
                .collect()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_table_reads_entering_and_leaving_the_baffle() {
        // 行は前、列は今。`InBaffle` が添字 0、`Open` が添字 1。
        assert_eq!(
            EDGES[Baffle::Open as usize][Baffle::InBaffle as usize],
            Edge::Began
        );
        assert_eq!(
            EDGES[Baffle::InBaffle as usize][Baffle::Open as usize],
            Edge::Ended
        );
        assert_eq!(
            EDGES[Baffle::Open as usize][Baffle::Open as usize],
            Edge::Stayed
        );
    }

    #[test]
    fn edge_table_reads_detection_and_masking_changes() {
        assert_eq!(
            EDGES[DetectionState::NotDetected as usize][DetectionState::Detected as usize],
            Edge::Began
        );
        assert_eq!(
            EDGES[DetectionState::Detected as usize][DetectionState::NotDetected as usize],
            Edge::Ended
        );
        assert_eq!(
            EDGES[Masking::Clear as usize][Masking::Masked as usize],
            Edge::Began
        );
        assert_eq!(
            EDGES[Masking::Masked as usize][Masking::Clear as usize],
            Edge::Ended
        );
    }
}
