//! 3 海域の定義値。数値の出典は `docs/detailed-design/ocean-scenario.md` 3 章。
//!
//! ここの値は有限・非負などの約束を満たす静的な定義値だけ。変換の失敗は定義の書き間違いなので、
//! 下のマクロは `from_const` か `expect` で止め、単体テスト（tests/ocean_scenario.rs の値の確認）で見つける。

use std::sync::Arc;

use super::{
    AreaDefinition, AreaName, AreaParts, BreakthroughLine, Circle, Current, EncirclementArea,
    Entity, EntityKind, Ice, LayerStrength, ObjectiveText, OwnStart, Route, RouteMode,
    SurfacingPosition, TerrainSeed, TerrainShape, TerrainSpec, Thermocline,
};
use crate::units::{
    AreaId, Depth, Distance, Finite, Heading, HorizontalPosition, PlacementName, Speed,
};

macro_rules! pos {
    ($east:expr, $north:expr) => {
        HorizontalPosition::new(Finite::from_const($east), Finite::from_const($north))
    };
}

macro_rules! depth {
    ($raw:expr) => {
        Depth::from_const($raw)
    };
}

macro_rules! dist {
    ($raw:expr) => {
        Distance::from_const($raw)
    };
}

macro_rules! knots {
    ($raw:expr) => {
        Speed::from_const($raw)
    };
}

macro_rules! heading {
    ($raw:expr) => {
        Heading::wrap(Finite::from_const($raw))
    };
}

macro_rules! strength {
    ($raw:expr) => {
        LayerStrength::from_const($raw)
    };
}

macro_rules! area_name {
    ($raw:expr) => {
        AreaName::new($raw).expect("static area name is within 1..=40 characters")
    };
}

macro_rules! objective {
    ($raw:expr) => {
        ObjectiveText::new($raw).expect("static objective text is within 1..=120 characters")
    };
}

macro_rules! area_id {
    ($raw:expr) => {
        AreaId::parse($raw).expect("static area id is well formed")
    };
}

macro_rules! placement {
    ($raw:expr) => {
        PlacementName::new($raw).expect("static placement name is well formed")
    };
}

/// 経路を持つ配置。深度の有無と種別の整合は `Entity::new` が見る。
fn entity(
    name: PlacementName,
    kind: EntityKind,
    path: &[HorizontalPosition],
    mode: RouteMode,
    depth: Option<Depth>,
) -> Option<Entity> {
    let start = path.first().copied()?;
    Entity::new(name, kind, start, depth, Route::new(path.to_vec(), mode))
}

fn stationary(name: PlacementName, kind: EntityKind, at: HorizontalPosition) -> Option<Entity> {
    Entity::new(name, kind, at, None, Route::stationary())
}

fn start_shared(position: HorizontalPosition, depth: Depth) -> OwnStart {
    OwnStart::new(position, heading!(0.0), depth, knots!(0.0))
}

/// 3 海域の定義を、固定の順序で返す。
pub(super) fn definitions() -> Vec<AreaDefinition> {
    vec![tokyo_sagami(), okinawa(), arctic_bering()]
}

fn tokyo_sagami() -> AreaDefinition {
    let entities: Vec<Entity> = [
        entity(
            placement!("T-C1"),
            EntityKind::CivilianTanker,
            &[pos!(-1500.0, -600.0), pos!(1500.0, -600.0)],
            RouteMode::BackAndForth,
            None,
        ),
        entity(
            placement!("T-C2"),
            EntityKind::CivilianTanker,
            &[pos!(1500.0, 600.0), pos!(-1500.0, 600.0)],
            RouteMode::BackAndForth,
            None,
        ),
        entity(
            placement!("T-E1"),
            EntityKind::EnemySurfaceShip,
            &[
                pos!(-1200.0, 1000.0),
                pos!(1200.0, 1000.0),
                pos!(1200.0, 1500.0),
                pos!(-1200.0, 1500.0),
            ],
            RouteMode::Loop,
            None,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    AreaDefinition::from_parts(AreaParts {
        id: area_id!("tokyo-sagami"),
        name: area_name!("東京湾・相模トラフ突破戦"),
        objective: objective!(
            "北の突破線を越えて相模トラフへ抜ける。敵の魚雷の命中、敵艦や海底との衝突で自艦を失うと失敗になる。"
        ),
        terrain: TerrainSpec {
            seed: TerrainSeed::new(20_260_601),
            shape: TerrainShape::Slope,
            shallowest: depth!(150.0),
            deepest: depth!(500.0),
        },
        thermocline: Thermocline::new(depth!(80.0), strength!(0.3)),
        current: None,
        ice: None,
        polynyas: Vec::new(),
        own_start: start_shared(pos!(0.0, -1800.0), depth!(100.0)),
        entities,
        figure: Arc::new(BreakthroughLine::new(
            pos!(-2000.0, 1800.0),
            pos!(2000.0, 1800.0),
        )),
    })
}

fn okinawa() -> AreaDefinition {
    let entities: Vec<Entity> = [
        entity(
            placement!("O-C1"),
            EntityKind::CivilianTanker,
            &[pos!(-1200.0, 500.0), pos!(-1200.0, -900.0)],
            RouteMode::BackAndForth,
            None,
        ),
        entity(
            placement!("O-E1"),
            EntityKind::EnemySurfaceShip,
            &[
                pos!(1000.0, 0.0),
                pos!(0.0, 1000.0),
                pos!(-1000.0, 0.0),
                pos!(0.0, -1000.0),
            ],
            RouteMode::Loop,
            None,
        ),
        entity(
            placement!("O-E2"),
            EntityKind::EnemySurfaceShip,
            &[
                pos!(-1000.0, 0.0),
                pos!(0.0, -1000.0),
                pos!(1000.0, 0.0),
                pos!(0.0, 1000.0),
            ],
            RouteMode::Loop,
            None,
        ),
        entity(
            placement!("O-E3"),
            EntityKind::EnemyHelicopter,
            &[
                pos!(0.0, 1200.0),
                pos!(1200.0, 0.0),
                pos!(0.0, -1200.0),
                pos!(-1200.0, 0.0),
            ],
            RouteMode::Loop,
            None,
        ),
        entity(
            placement!("O-E4"),
            EntityKind::EnemySubmarine,
            &[
                pos!(0.0, 900.0),
                pos!(600.0, 600.0),
                pos!(0.0, 300.0),
                pos!(-600.0, 600.0),
            ],
            RouteMode::Loop,
            Some(depth!(200.0)),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    AreaDefinition::from_parts(AreaParts {
        id: area_id!("okinawa"),
        name: area_name!("沖縄沖・第 7 艦隊大包囲網"),
        objective: objective!(
            "第 7 艦隊の包囲網の範囲から外へ離脱する。敵の魚雷の命中、敵艦や海底との衝突で自艦を失うと失敗になる。"
        ),
        terrain: TerrainSpec {
            seed: TerrainSeed::new(20_260_602),
            shape: TerrainShape::Basin,
            shallowest: depth!(300.0),
            deepest: depth!(500.0),
        },
        thermocline: Thermocline::new(depth!(120.0), strength!(0.8)),
        current: Current::new(heading!(45.0), knots!(2.0)),
        ice: None,
        polynyas: Vec::new(),
        own_start: start_shared(pos!(0.0, -200.0), depth!(150.0)),
        entities,
        figure: Arc::new(EncirclementArea::new(Circle::new(
            pos!(0.0, 0.0),
            dist!(1500.0),
        ))),
    })
}

fn arctic_bering() -> AreaDefinition {
    let entities: Vec<Entity> = [
        stationary(
            placement!("A-I1"),
            EntityKind::Iceberg,
            pos!(-600.0, -500.0),
        ),
        stationary(placement!("A-I2"), EntityKind::Iceberg, pos!(700.0, 300.0)),
        stationary(
            placement!("A-I3"),
            EntityKind::Iceberg,
            pos!(-300.0, 1000.0),
        ),
        entity(
            placement!("A-E1"),
            EntityKind::EnemySubmarine,
            &[pos!(-800.0, 400.0), pos!(800.0, 400.0)],
            RouteMode::BackAndForth,
            Some(depth!(100.0)),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    AreaDefinition::from_parts(AreaParts {
        id: area_id!("arctic-bering"),
        name: area_name!("北極海・ベーリング海峡"),
        objective: objective!(
            "氷盤の下を進み、氷盤の開口部（ポリニア）へ達して浮上位置に着く。敵の魚雷の命中、敵艦や海底との衝突で自艦を失うと失敗になる。"
        ),
        terrain: TerrainSpec {
            seed: TerrainSeed::new(20_260_603),
            shape: TerrainShape::Shelf,
            shallowest: depth!(150.0),
            deepest: depth!(250.0),
        },
        thermocline: Thermocline::new(depth!(60.0), strength!(0.3)),
        current: None,
        ice: Some(Ice::new(depth!(20.0))),
        polynyas: vec![
            Circle::new(pos!(0.0, 1500.0), dist!(150.0)),
            Circle::new(pos!(-1200.0, 200.0), dist!(120.0)),
        ],
        own_start: start_shared(pos!(0.0, -1700.0), depth!(80.0)),
        entities,
        figure: Arc::new(SurfacingPosition::new(Circle::new(
            pos!(0.0, 1500.0),
            dist!(60.0),
        ))),
    })
}
