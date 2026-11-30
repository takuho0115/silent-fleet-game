//! 3 海域の定義値。数値の出典は `docs/detailed-design/ocean-scenario.md` 3 章。

use super::{
    AreaDefinition, AreaName, AreaParts, Circle, Current, Entity, EntityKind, Figure, Ice, LayerStrength,
    ObjectiveText, OwnStart, Route, RouteMode, TerrainSeed, TerrainShape, TerrainSpec, Thermocline,
};
use crate::units::{AreaId, Depth, Distance, Finite, Heading, HorizontalPosition, Speed};

// 以下の変換は静的な定義値（有限・非負の定数）だけに使う。失敗は定義の書き間違いなので、
// 単体テスト（tests/ocean_scenario.rs の値の転記の確認）で必ず見つかるよう expect で止める。

fn finite(raw: f32) -> Finite { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    Finite::new(raw).expect("static definition value is finite")
}

fn pos(east: f32, north: f32) -> HorizontalPosition { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    HorizontalPosition::new(finite(east), finite(north))
}

fn depth(raw: f32) -> Depth { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    Depth::new(finite(raw)).expect("static depth is not negative")
}

fn dist(raw: f32) -> Distance { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    Distance::new(finite(raw)).expect("static distance is not negative")
}

fn knots(raw: f32) -> Speed { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    Speed::new(finite(raw))
}

fn heading(raw: f32) -> Heading { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    Heading::wrap(finite(raw))
}

fn strength(raw: f32) -> LayerStrength { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    LayerStrength::new(finite(raw)).expect("static strength is within 0..=1")
}

fn id(raw: &str) -> AreaId { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    AreaId::parse(raw).expect("static area id is well formed")
}

fn route(points: &[(f32, f32)], mode: RouteMode) -> Route { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    Route::new(points.iter().map(|&(e, n)| pos(e, n)).collect(), mode)
}

/// 経路を持つ配置。深度の有無と種別の整合は `Entity::new` が見る。
fn entity(
    name: &'static str, // primitive-ok: 型定義に 配置の名前 の型が無い
    kind: EntityKind,
    path: &[(f32, f32)], // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    mode: RouteMode,
    depth_m: Option<f32>, // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
) -> Option<Entity> {
    let start: HorizontalPosition = path.first().map(|&(e, n)| pos(e, n))?;
    Entity::new(name, kind, start, depth_m.map(depth), route(path, mode))
}

fn stationary(
    name: &'static str, // primitive-ok: 型定義に 配置の名前 の型が無い
    kind: EntityKind,
    at: (f32, f32), // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
) -> Option<Entity> {
    Entity::new(name, kind, pos(at.0, at.1), None, Route::stationary())
}

fn start_shared(east: f32, north: f32, depth_m: f32) -> OwnStart { // primitive-ok: 型定義に 静的な定義値の変換 の型が無い
    OwnStart::new(pos(east, north), heading(0.0), depth(depth_m), knots(0.0))
}

/// 3 海域の定義を、固定の順序で返す。
pub(super) fn definitions() -> Vec<AreaDefinition> {
    vec![tokyo_sagami(), okinawa(), arctic_bering()]
}

fn tokyo_sagami() -> AreaDefinition {
    let entities: Vec<Entity> = [
        entity("T-C1", EntityKind::CivilianTanker, &[(-1500.0, -600.0), (1500.0, -600.0)], RouteMode::BackAndForth, None),
        entity("T-C2", EntityKind::CivilianTanker, &[(1500.0, 600.0), (-1500.0, 600.0)], RouteMode::BackAndForth, None),
        entity(
            "T-E1",
            EntityKind::EnemySurfaceShip,
            &[(-1200.0, 1000.0), (1200.0, 1000.0), (1200.0, 1500.0), (-1200.0, 1500.0)],
            RouteMode::Loop,
            None,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    AreaDefinition::from_parts(AreaParts {
        id: id("tokyo-sagami"),
        name: AreaName("東京湾・相模トラフ突破戦"),
        objective: ObjectiveText(
            "北の突破線を越えて相模トラフへ抜ける。敵の魚雷の命中、敵艦や海底との衝突で自艦を失うと失敗になる。",
        ),
        terrain: TerrainSpec {
            seed: TerrainSeed::new(20_260_601),
            shape: TerrainShape::Slope,
            shallowest: depth(150.0),
            deepest: depth(500.0),
        },
        thermocline: Thermocline::new(depth(80.0), strength(0.3)),
        current: None,
        ice: None,
        polynyas: Vec::new(),
        own_start: start_shared(0.0, -1800.0, 100.0),
        entities,
        figure: Figure::BreakthroughLine { from: pos(-2000.0, 1800.0), to: pos(2000.0, 1800.0) },
    })
}

fn okinawa() -> AreaDefinition {
    let entities: Vec<Entity> = [
        entity("O-C1", EntityKind::CivilianTanker, &[(-1200.0, 500.0), (-1200.0, -900.0)], RouteMode::BackAndForth, None),
        entity(
            "O-E1",
            EntityKind::EnemySurfaceShip,
            &[(1000.0, 0.0), (0.0, 1000.0), (-1000.0, 0.0), (0.0, -1000.0)],
            RouteMode::Loop,
            None,
        ),
        entity(
            "O-E2",
            EntityKind::EnemySurfaceShip,
            &[(-1000.0, 0.0), (0.0, -1000.0), (1000.0, 0.0), (0.0, 1000.0)],
            RouteMode::Loop,
            None,
        ),
        entity(
            "O-E3",
            EntityKind::EnemyHelicopter,
            &[(0.0, 1200.0), (1200.0, 0.0), (0.0, -1200.0), (-1200.0, 0.0)],
            RouteMode::Loop,
            None,
        ),
        entity(
            "O-E4",
            EntityKind::EnemySubmarine,
            &[(0.0, 900.0), (600.0, 600.0), (0.0, 300.0), (-600.0, 600.0)],
            RouteMode::Loop,
            Some(200.0),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    AreaDefinition::from_parts(AreaParts {
        id: id("okinawa"),
        name: AreaName("沖縄沖・第 7 艦隊大包囲網"),
        objective: ObjectiveText(
            "第 7 艦隊の包囲網の範囲から外へ離脱する。敵の魚雷の命中、敵艦や海底との衝突で自艦を失うと失敗になる。",
        ),
        terrain: TerrainSpec {
            seed: TerrainSeed::new(20_260_602),
            shape: TerrainShape::Basin,
            shallowest: depth(300.0),
            deepest: depth(500.0),
        },
        thermocline: Thermocline::new(depth(120.0), strength(0.8)),
        current: Current::new(heading(45.0), knots(2.0)),
        ice: None,
        polynyas: Vec::new(),
        own_start: start_shared(0.0, -200.0, 150.0),
        entities,
        figure: Figure::EncirclementArea(Circle::new(pos(0.0, 0.0), dist(1500.0))),
    })
}

fn arctic_bering() -> AreaDefinition {
    let entities: Vec<Entity> = [
        stationary("A-I1", EntityKind::Iceberg, (-600.0, -500.0)),
        stationary("A-I2", EntityKind::Iceberg, (700.0, 300.0)),
        stationary("A-I3", EntityKind::Iceberg, (-300.0, 1000.0)),
        entity(
            "A-E1",
            EntityKind::EnemySubmarine,
            &[(-800.0, 400.0), (800.0, 400.0)],
            RouteMode::BackAndForth,
            Some(100.0),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    AreaDefinition::from_parts(AreaParts {
        id: id("arctic-bering"),
        name: AreaName("北極海・ベーリング海峡"),
        objective: ObjectiveText(
            "氷盤の下を進み、氷盤の開口部（ポリニア）へ達して浮上位置に着く。敵の魚雷の命中、敵艦や海底との衝突で自艦を失うと失敗になる。",
        ),
        terrain: TerrainSpec {
            seed: TerrainSeed::new(20_260_603),
            shape: TerrainShape::Shelf,
            shallowest: depth(150.0),
            deepest: depth(250.0),
        },
        thermocline: Thermocline::new(depth(60.0), strength(0.3)),
        current: None,
        ice: Some(Ice::new(depth(20.0))),
        polynyas: vec![
            Circle::new(pos(0.0, 1500.0), dist(150.0)),
            Circle::new(pos(-1200.0, 200.0), dist(120.0)),
        ],
        own_start: start_shared(0.0, -1700.0, 80.0),
        entities,
        figure: Figure::SurfacingPosition(Circle::new(pos(0.0, 1500.0), dist(60.0))),
    })
}
