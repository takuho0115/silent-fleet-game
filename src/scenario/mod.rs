//! C-02 海域定義。3 海域の変わらない定義を値だけで持つ。探知・衝突・達成の判定はしない。
//!
//! 出典: `docs/detailed-design/ocean-scenario.md` 2.2、3 章、5 章。

mod data;

use crate::units::{AreaId, Depth, Distance, Finite, Heading, HorizontalPosition, Speed};

/// 海域の一辺（m）。3 海域とも同じ。
pub const AREA_SIDE_M: f32 = 4000.0; // primitive-ok: 型定義に 海域の広さ の定数型が無い

/// 海域の名称。空でなく 40 文字以内の決まった文言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaName(&'static str); // primitive-ok: 型定義に 表示用の文言 の型が無い

impl AreaName {
    pub fn as_str(&self) -> &str { // primitive-ok: 型定義に 表示用の文言 の型が無い
        self.0
    }
}

/// 任務の目的の文言。達成条件と失敗条件の両方を含む決まった文言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectiveText(&'static str); // primitive-ok: 型定義に 表示用の文言 の型が無い

impl ObjectiveText {
    pub fn as_str(&self) -> &str { // primitive-ok: 型定義に 表示用の文言 の型が無い
        self.0
    }
}

/// 地形の乱数のシード。海域ごとに固定する。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TerrainSeed(u32); // primitive-ok: 型定義に 地形のシード の型が無い

impl TerrainSeed {
    pub const fn new(raw: u32) -> TerrainSeed { // primitive-ok: 型定義に 地形のシード の型が無い
        TerrainSeed(raw)
    }

    pub fn get(self) -> u32 { // primitive-ok: 型定義に 地形のシード の型が無い
        self.0
    }
}

/// 地形の形の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainShape {
    /// 南が浅く北が深い斜面。
    Slope,
    /// 中央が深い盆地。
    Basin,
    /// 全体が浅い大陸棚。
    Shelf,
}

/// 地形のもと。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainSpec {
    pub seed: TerrainSeed,
    pub shape: TerrainShape,
    pub shallowest: Depth,
    pub deepest: Depth,
}

/// サーモクラインの強さ。0 以上 1 以下。意味づけ（探知距離の縮み方）は C-04 が決める。
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct LayerStrength(f32); // primitive-ok: 型定義に 層の強さ の型が無い

impl LayerStrength {
    pub fn new(raw: Finite) -> Option<LayerStrength> {
        if (0.0..=1.0).contains(&raw.get()) { Some(LayerStrength(raw.get())) } else { None }
    }

    pub fn get(self) -> f32 { // primitive-ok: 型定義に 層の強さ の型が無い
        self.0
    }
}

/// サーモクライン（E-13）。海域で一様。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thermocline {
    depth: Depth,
    strength: LayerStrength,
}

impl Thermocline {
    pub fn new(depth: Depth, strength: LayerStrength) -> Thermocline {
        Thermocline { depth, strength }
    }

    pub fn depth(self) -> Depth {
        self.depth
    }

    pub fn strength(self) -> LayerStrength {
        self.strength
    }
}

/// 海流。流れて行く向きと速さ。「なし」は `Option` で表す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Current {
    heading: Heading,
    speed: Speed,
}

impl Current {
    /// 速さが負の海流は作れない。
    pub fn new(heading: Heading, speed: Speed) -> Option<Current> {
        if speed.get() >= 0.0 { Some(Current { heading, speed }) } else { None }
    }

    pub fn heading(self) -> Heading {
        self.heading
    }

    pub fn speed(self) -> Speed {
        self.speed
    }
}

/// 氷盤。下面の深度が海域全体で一様。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ice {
    underside: Depth,
}

impl Ice {
    pub fn new(underside: Depth) -> Ice {
        Ice { underside }
    }

    pub fn underside(self) -> Depth {
        self.underside
    }
}

/// 円。ポリニア・包囲網・浮上位置が使う。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    center: HorizontalPosition,
    radius: Distance,
}

impl Circle {
    pub fn new(center: HorizontalPosition, radius: Distance) -> Circle {
        Circle { center, radius }
    }

    pub fn center(self) -> HorizontalPosition {
        self.center
    }

    pub fn radius(self) -> Distance {
        self.radius
    }

    /// 境界の上も含める（ポリニアの境界の上は「氷盤なし」とするため）。
    pub fn contains_inclusive(self, point: HorizontalPosition) -> bool { // primitive-ok: 型定義に 真偽の判定結果 の型が無い
        let de: f32 = point.east().get() - self.center.east().get(); // primitive-ok: 距離の計算の途中値
        let dn: f32 = point.north().get() - self.center.north().get(); // primitive-ok: 距離の計算の途中値
        de * de + dn * dn <= self.radius.get() * self.radius.get()
    }
}

/// ポリニア（E-18）。氷盤の開口部。
pub type Polynya = Circle;

/// 経路の巡り方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteMode {
    /// 端で折り返す。
    BackAndForth,
    /// 最後の点から最初の点へ戻る。
    Loop,
    /// 動かない。点を持たない。
    Stationary,
}

/// 経路。点の列と巡り方。
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    points: Vec<HorizontalPosition>,
    mode: RouteMode,
}

impl Route {
    pub fn new(points: Vec<HorizontalPosition>, mode: RouteMode) -> Route {
        Route { points, mode }
    }

    pub fn stationary() -> Route {
        Route { points: Vec::new(), mode: RouteMode::Stationary }
    }

    pub fn points(&self) -> &[HorizontalPosition] {
        &self.points
    }

    pub fn mode(&self) -> RouteMode {
        self.mode
    }
}

/// 配置する対象の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    CivilianTanker,
    EnemySurfaceShip,
    EnemyHelicopter,
    EnemySubmarine,
    Iceberg,
}

impl EntityKind {
    pub fn is_civilian_vessel(self) -> bool { // primitive-ok: 型定義に 真偽の判定結果 の型が無い
        self == EntityKind::CivilianTanker
    }

    pub fn is_surface_ship(self) -> bool { // primitive-ok: 型定義に 真偽の判定結果 の型が無い
        self == EntityKind::EnemySurfaceShip
    }

    pub fn is_helicopter(self) -> bool { // primitive-ok: 型定義に 真偽の判定結果 の型が無い
        self == EntityKind::EnemyHelicopter
    }

    pub fn is_submarine(self) -> bool { // primitive-ok: 型定義に 真偽の判定結果 の型が無い
        self == EntityKind::EnemySubmarine
    }

    pub fn is_iceberg(self) -> bool { // primitive-ok: 型定義に 真偽の判定結果 の型が無い
        self == EntityKind::Iceberg
    }
}

/// 配置定義（E-17）。開始位置と経路は定義にだけ持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    name: &'static str, // primitive-ok: 型定義に 配置の名前 の型が無い
    kind: EntityKind,
    start: HorizontalPosition,
    depth: Option<Depth>,
    route: Route,
}

impl Entity {
    /// 深度を持てるのは敵原潜だけ。それ以外に深度を渡すと `None`。
    pub fn new(
        name: &'static str, // primitive-ok: 型定義に 配置の名前 の型が無い
        kind: EntityKind,
        start: HorizontalPosition,
        depth: Option<Depth>,
        route: Route,
    ) -> Option<Entity> {
        if kind.is_submarine() != depth.is_some() {
            return None;
        }
        Some(Entity { name, kind, start, depth, route })
    }

    pub fn name(&self) -> &str { // primitive-ok: 型定義に 配置の名前 の型が無い
        self.name
    }

    pub fn kind(&self) -> EntityKind {
        self.kind
    }

    pub fn start(&self) -> HorizontalPosition {
        self.start
    }

    pub fn depth(&self) -> Option<Depth> {
        self.depth
    }

    pub fn route(&self) -> &Route {
        &self.route
    }
}

/// 達成条件の図形の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FigureKind {
    BreakthroughLine,
    EncirclementArea,
    SurfacingPosition,
}

/// 達成条件の図形。海域ごとに別の型の値を持ち、ほかの海域の項目へ値を詰めない。判定は C-11。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Figure {
    /// 南から北へ越える線分。
    BreakthroughLine { from: HorizontalPosition, to: HorizontalPosition },
    /// 外へ出たときに達成する円。
    EncirclementArea(Circle),
    /// 中に着いたときに達成する円。
    SurfacingPosition(Circle),
}

impl Figure {
    pub fn kind(self) -> FigureKind {
        match self {
            Figure::BreakthroughLine { .. } => FigureKind::BreakthroughLine,
            Figure::EncirclementArea(_) => FigureKind::EncirclementArea,
            Figure::SurfacingPosition(_) => FigureKind::SurfacingPosition,
        }
    }

    pub fn as_circle(self) -> Option<Circle> {
        match self {
            Figure::EncirclementArea(c) | Figure::SurfacingPosition(c) => Some(c),
            Figure::BreakthroughLine { .. } => None,
        }
    }

    pub fn as_line(self) -> Option<(HorizontalPosition, HorizontalPosition)> {
        match self {
            Figure::BreakthroughLine { from, to } => Some((from, to)),
            _ => None,
        }
    }

    /// 試験用。種類が違えばパニックする（本番の経路は `as_circle` を使う）。
    #[cfg(feature = "test-support")]
    pub fn center(self) -> HorizontalPosition {
        self.as_circle().expect("circle figure").center()
    }

    /// 試験用。種類が違えばパニックする。
    #[cfg(feature = "test-support")]
    pub fn radius(self) -> Distance {
        self.as_circle().expect("circle figure").radius()
    }

    /// 試験用。種類が違えばパニックする。
    #[cfg(feature = "test-support")]
    pub fn endpoints(self) -> (HorizontalPosition, HorizontalPosition) {
        self.as_line().expect("line figure")
    }
}

/// 自艦の開始。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnStart {
    position: HorizontalPosition,
    heading: Heading,
    depth: Depth,
    speed: Speed,
}

impl OwnStart {
    pub fn new(position: HorizontalPosition, heading: Heading, depth: Depth, speed: Speed) -> OwnStart {
        OwnStart { position, heading, depth, speed }
    }

    pub fn position(self) -> HorizontalPosition {
        self.position
    }

    pub fn heading(self) -> Heading {
        self.heading
    }

    pub fn depth(self) -> Depth {
        self.depth
    }

    pub fn speed(self) -> Speed {
        self.speed
    }
}

/// 海域の概要（IF-02-01）。
#[derive(Debug, Clone, PartialEq)]
pub struct AreaSummary {
    id: AreaId,
    name: AreaName,
    objective: ObjectiveText,
}

impl AreaSummary {
    pub fn id(&self) -> &AreaId {
        &self.id
    }

    pub fn name(&self) -> &str { // primitive-ok: 型定義に 表示用の文言 の型が無い
        self.name.as_str()
    }

    pub fn objective(&self) -> &str { // primitive-ok: 型定義に 表示用の文言 の型が無い
        self.objective.as_str()
    }
}

/// 定義が不変条件を満たさないことを表す失敗。静的な値なのでふだんは起きない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefinitionFault {
    DepthRangeInverted,
    PositionOutOfArea,
    NonPositiveRadius,
}

/// 海域定義（E-05）。
#[derive(Debug, Clone, PartialEq)]
pub struct AreaDefinition {
    id: AreaId,
    name: AreaName,
    objective: ObjectiveText,
    terrain: TerrainSpec,
    thermocline: Thermocline,
    current: Option<Current>,
    ice: Option<Ice>,
    polynyas: Vec<Polynya>,
    own_start: OwnStart,
    entities: Vec<Entity>,
    figure: Figure,
}

/// 組み立てに渡す値の束。
pub(crate) struct AreaParts {
    pub id: AreaId,
    pub name: AreaName,
    pub objective: ObjectiveText,
    pub terrain: TerrainSpec,
    pub thermocline: Thermocline,
    pub current: Option<Current>,
    pub ice: Option<Ice>,
    pub polynyas: Vec<Polynya>,
    pub own_start: OwnStart,
    pub entities: Vec<Entity>,
    pub figure: Figure,
}

impl AreaDefinition {
    pub(crate) fn from_parts(p: AreaParts) -> AreaDefinition {
        AreaDefinition {
            id: p.id,
            name: p.name,
            objective: p.objective,
            terrain: p.terrain,
            thermocline: p.thermocline,
            current: p.current,
            ice: p.ice,
            polynyas: p.polynyas,
            own_start: p.own_start,
            entities: p.entities,
            figure: p.figure,
        }
    }

    pub fn id(&self) -> &AreaId {
        &self.id
    }

    pub fn summary(&self) -> AreaSummary {
        AreaSummary { id: self.id.clone(), name: self.name, objective: self.objective }
    }

    pub fn terrain(&self) -> TerrainSpec {
        self.terrain
    }

    pub fn seed(&self) -> u32 { // primitive-ok: 型定義に 地形のシード の型が無い（試験が u32 を比べる）
        self.terrain.seed.get()
    }

    pub fn shallowest(&self) -> Depth {
        self.terrain.shallowest
    }

    pub fn deepest(&self) -> Depth {
        self.terrain.deepest
    }

    pub fn thermocline(&self) -> Thermocline {
        self.thermocline
    }

    pub fn current(&self) -> Option<Current> {
        self.current
    }

    pub fn ice(&self) -> Option<Ice> {
        self.ice
    }

    pub fn polynyas(&self) -> Vec<Polynya> {
        self.polynyas.clone()
    }

    pub fn own_start(&self) -> OwnStart {
        self.own_start
    }

    pub fn entities(&self) -> Vec<Entity> {
        self.entities.clone()
    }

    pub fn find_entity(&self, name: &str) -> Option<&Entity> { // primitive-ok: 型定義に 配置の名前 の型が無い
        self.entities.iter().find(|e| e.name() == name)
    }

    /// 試験用。名前が無ければパニックする（本番の経路は `find_entity`）。
    #[cfg(feature = "test-support")]
    pub fn entity(&self, name: &str) -> Entity { // primitive-ok: 型定義に 配置の名前 の型が無い
        self.find_entity(name).cloned().expect("known entity name")
    }

    pub fn achievement_figure(&self) -> Figure {
        self.figure
    }

    /// 試験用。浮上位置の図形を持たない海域ではパニックする。
    #[cfg(feature = "test-support")]
    pub fn surfacing_circle(&self) -> Circle {
        match self.figure {
            Figure::SurfacingPosition(c) => c,
            _ => panic!("this area has no surfacing position"),
        }
    }

    /// 開始位置・配置と経路の点・図形・ポリニアの中心をすべて返す。
    pub fn all_positions(&self) -> Vec<HorizontalPosition> {
        let mut out: Vec<HorizontalPosition> = vec![self.own_start.position];
        for e in &self.entities {
            out.push(e.start());
            out.extend_from_slice(e.route().points());
        }
        match self.figure {
            Figure::BreakthroughLine { from, to } => out.extend([from, to]),
            Figure::EncirclementArea(c) | Figure::SurfacingPosition(c) => out.push(c.center()),
        }
        out.extend(self.polynyas.iter().map(|p| p.center()));
        out
    }

    /// 不変条件のうち、地形の準備が前提にするものを確かめる。
    pub fn validate(&self) -> Result<(), DefinitionFault> {
        if self.terrain.shallowest >= self.terrain.deepest {
            return Err(DefinitionFault::DepthRangeInverted);
        }
        let half: f32 = AREA_SIDE_M / 2.0; // primitive-ok: 範囲の計算の途中値
        let inside = |p: &HorizontalPosition| p.east().get().abs() <= half && p.north().get().abs() <= half;
        if !self.all_positions().iter().all(inside) {
            return Err(DefinitionFault::PositionOutOfArea);
        }
        if self.polynyas.iter().any(|p| p.radius().get() <= 0.0) {
            return Err(DefinitionFault::NonPositiveRadius);
        }
        Ok(())
    }

    /// 試験用。不変条件を破る定義（最浅が最深より深い）。
    #[cfg(feature = "test-support")]
    pub fn invalid_for_test() -> AreaDefinition {
        let mut d: AreaDefinition = data::definitions().remove(0);
        std::mem::swap(&mut d.terrain.shallowest, &mut d.terrain.deepest);
        d
    }
}

/// 海域の一覧。順序は固定（東京湾、沖縄沖、北極海）。
pub fn list() -> Vec<AreaSummary> {
    data::definitions().iter().map(AreaDefinition::summary).collect()
}

/// 海域 ID から定義を引く。ID の完全一致だけで探す。
pub fn lookup(id: &AreaId) -> Option<AreaDefinition> {
    data::definitions().into_iter().find(|d| d.id() == id)
}
