//! C-02 海域定義。3 海域の変わらない定義を値だけで持つ。探知・衝突・達成の判定はしない。
//!
//! 出典: `docs/detailed-design/ocean-scenario.md` 2.2、3 章、5 章。

mod data;

use std::fmt::Debug;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::bridge::events::{absolute, number};
use crate::mission::judge::{CrossLine, Goal, LeaveCircle, SURFACING_DEPTH_LIMIT, Surface};
use crate::units::{
    AreaId, Containment, Depth, Distance, Finite, Heading, HorizontalPosition, PlacementName,
    Speed, WireName,
};

pub use crate::units::{AreaName, LayerStrength, ObjectiveText, TerrainSeed};

/// 海域の一辺。3 海域とも同じ。
pub const AREA_SIDE_M: Distance = Distance::from_const(4000.0);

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

impl TerrainShape {
    /// 宣言順の全部の値（表の添字と長さの確認に使う）。
    pub const ALL: [TerrainShape; 3] = [
        TerrainShape::Slope,
        TerrainShape::Basin,
        TerrainShape::Shelf,
    ];
}

/// 地形のもと。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainSpec {
    pub seed: TerrainSeed,
    pub shape: TerrainShape,
    pub shallowest: Depth,
    pub deepest: Depth,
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
        if speed.get() >= 0.0 {
            Some(Current { heading, speed })
        } else {
            None
        }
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
    pub fn contains_inclusive(self, point: HorizontalPosition) -> Containment {
        let de = point.east().get() - self.center.east().get();
        let dn = point.north().get() - self.center.north().get();
        let r = self.radius.get();
        if de * de + dn * dn <= r * r {
            Containment::Inside
        } else {
            Containment::Outside
        }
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
        Route {
            points: Vec::new(),
            mode: RouteMode::Stationary,
        }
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
    /// 宣言順の全部の値（表の添字と長さの確認に使う）。
    pub const ALL: [EntityKind; 5] = [
        EntityKind::CivilianTanker,
        EntityKind::EnemySurfaceShip,
        EntityKind::EnemyHelicopter,
        EntityKind::EnemySubmarine,
        EntityKind::Iceberg,
    ];

    /// 種別ごとの深度の決まり。宣言順の添字で引く。
    fn depth_rule(self) -> DepthRule {
        DEPTH_RULES[self as usize]
    }
}

/// 深度の決まり。敵原潜だけが深度を持ち、ほかは持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DepthRule {
    Required,
    Forbidden,
}

impl DepthRule {
    /// 深度の有無が決まりに合えば、その深度を返す。合わないときは `None`。
    /// 戻り値の外側の `Option` が拒否、内側の `Option` が深度の有無。
    fn checked(self, depth: Option<Depth>) -> Option<Option<Depth>> {
        DEPTH_CHECKS[self as usize](depth)
    }
}

/// 種別ごとの深度の決まり（`EntityKind::ALL` と同じ宣言順）。
const DEPTH_RULES: [DepthRule; 5] = [
    DepthRule::Forbidden,
    DepthRule::Forbidden,
    DepthRule::Forbidden,
    DepthRule::Required,
    DepthRule::Forbidden,
];

/// `DepthRule` の宣言順に並べた検査の表。
const DEPTH_CHECKS: [DepthCheck; 2] = [require_depth, forbid_depth];

/// 深度の検査の型。外側の `Option` が拒否、内側の `Option` が深度の有無。
type DepthCheck = fn(Option<Depth>) -> Option<Option<Depth>>;

fn require_depth(depth: Option<Depth>) -> Option<Option<Depth>> {
    depth.map(Some)
}

fn forbid_depth(depth: Option<Depth>) -> Option<Option<Depth>> {
    depth.map_or(Some(None), |_| None)
}

/// 配置定義（E-17）。開始位置と経路は定義にだけ持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    name: PlacementName,
    kind: EntityKind,
    start: HorizontalPosition,
    depth: Option<Depth>,
    route: Route,
}

impl Entity {
    /// 深度を持てるのは敵原潜だけ。それ以外に深度を渡すと `None`。
    pub fn new(
        name: PlacementName,
        kind: EntityKind,
        start: HorizontalPosition,
        depth: Option<Depth>,
        route: Route,
    ) -> Option<Entity> {
        let depth = kind.depth_rule().checked(depth)?;
        Some(Entity {
            name,
            kind,
            start,
            depth,
            route,
        })
    }

    pub fn name(&self) -> PlacementName {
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

/// 達成条件の図形の種類。値を持たない列挙（BR-01）。NTF-01 の `goal.kind` の名前は C-14 の表が持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FigureKind {
    BreakthroughLine,
    EncirclementArea,
    SurfacingPosition,
}

/// 達成条件の図形。場合ごとの型（`BreakthroughLine`・`EncirclementArea`・`SurfacingPosition`）が実装する。判定は C-11。
/// 使う側が必要な値を、このメソッドから直接受け取る（既定の実装は置かない）。
pub trait Figure: Debug + Send + Sync {
    fn kind(&self) -> FigureKind;
    /// 開始位置から達成条件を作る（C-11 の判定に渡す）。
    fn goal(&self, start: HorizontalPosition) -> Box<dyn Goal>;
    /// 図形の JSON（種類の名前は呼ぶ側が渡す）。
    fn goal_json(&self, kind: &WireName) -> Value;
    /// 図形の位置（突破線は 2 点、円は中心）。全部の位置の集計に使う。
    fn points(&self) -> Vec<HorizontalPosition>;
    /// 自艦を置く位置（試験の補助。達成させるときの位置）。
    fn chase_point(&self, start: HorizontalPosition) -> HorizontalPosition;
    /// 試験用。円でなければパニックする。
    #[cfg(feature = "test-support")]
    fn circle(&self) -> Circle;
    /// 試験用。浮上位置でなければパニックする。
    #[cfg(feature = "test-support")]
    fn surfacing(&self) -> Circle;
    /// 試験用。突破線でなければパニックする。
    #[cfg(feature = "test-support")]
    fn line(&self) -> (HorizontalPosition, HorizontalPosition);
}

/// 円の図形の、試験の補助で使う自艦の位置（範囲の外側・半径の外へ 100 m）。
fn outside_circle(area: Circle) -> HorizontalPosition {
    HorizontalPosition::new(
        Finite::or_zero(area.center().east().get() + area.radius().get() + 100.0),
        area.center().north(),
    )
}

/// 突破線。南から北へ越える線分。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakthroughLine {
    from: HorizontalPosition,
    to: HorizontalPosition,
}

impl BreakthroughLine {
    pub fn new(from: HorizontalPosition, to: HorizontalPosition) -> BreakthroughLine {
        BreakthroughLine { from, to }
    }
}

impl Figure for BreakthroughLine {
    fn kind(&self) -> FigureKind {
        FigureKind::BreakthroughLine
    }

    fn goal(&self, start: HorizontalPosition) -> Box<dyn Goal> {
        Box::new(CrossLine::new(self.from, self.to, start))
    }

    fn goal_json(&self, kind: &WireName) -> Value {
        json!({
            "kind": kind.as_str(),
            "from": absolute(self.from),
            "to": absolute(self.to),
        })
    }

    fn points(&self) -> Vec<HorizontalPosition> {
        vec![self.from, self.to]
    }

    fn chase_point(&self, start: HorizontalPosition) -> HorizontalPosition {
        HorizontalPosition::new(
            start.east(),
            Finite::or_zero(self.from.north().get().max(self.to.north().get()) + 100.0),
        )
    }

    #[cfg(feature = "test-support")]
    fn circle(&self) -> Circle {
        panic!("円の図形ではない")
    }

    #[cfg(feature = "test-support")]
    fn surfacing(&self) -> Circle {
        panic!("浮上位置の図形ではない")
    }

    #[cfg(feature = "test-support")]
    fn line(&self) -> (HorizontalPosition, HorizontalPosition) {
        (self.from, self.to)
    }
}

/// 包囲網の範囲。外へ出たときに達成する円。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EncirclementArea {
    area: Circle,
}

impl EncirclementArea {
    pub fn new(area: Circle) -> EncirclementArea {
        EncirclementArea { area }
    }
}

impl Figure for EncirclementArea {
    fn kind(&self) -> FigureKind {
        FigureKind::EncirclementArea
    }

    fn goal(&self, _start: HorizontalPosition) -> Box<dyn Goal> {
        Box::new(LeaveCircle::new(self.area))
    }

    fn goal_json(&self, kind: &WireName) -> Value {
        circle_goal(kind, self.area)
    }

    fn points(&self) -> Vec<HorizontalPosition> {
        vec![self.area.center()]
    }

    fn chase_point(&self, _start: HorizontalPosition) -> HorizontalPosition {
        outside_circle(self.area)
    }

    #[cfg(feature = "test-support")]
    fn circle(&self) -> Circle {
        self.area
    }

    #[cfg(feature = "test-support")]
    fn surfacing(&self) -> Circle {
        panic!("浮上位置の図形ではない")
    }

    #[cfg(feature = "test-support")]
    fn line(&self) -> (HorizontalPosition, HorizontalPosition) {
        panic!("突破線の図形ではない")
    }
}

/// 浮上位置。中に着いたときに達成する円。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfacingPosition {
    area: Circle,
}

impl SurfacingPosition {
    pub fn new(area: Circle) -> SurfacingPosition {
        SurfacingPosition { area }
    }
}

impl Figure for SurfacingPosition {
    fn kind(&self) -> FigureKind {
        FigureKind::SurfacingPosition
    }

    fn goal(&self, _start: HorizontalPosition) -> Box<dyn Goal> {
        Box::new(Surface::new(self.area, SURFACING_DEPTH_LIMIT))
    }

    fn goal_json(&self, kind: &WireName) -> Value {
        circle_goal(kind, self.area)
    }

    fn points(&self) -> Vec<HorizontalPosition> {
        vec![self.area.center()]
    }

    fn chase_point(&self, _start: HorizontalPosition) -> HorizontalPosition {
        outside_circle(self.area)
    }

    #[cfg(feature = "test-support")]
    fn circle(&self) -> Circle {
        self.area
    }

    #[cfg(feature = "test-support")]
    fn surfacing(&self) -> Circle {
        self.area
    }

    #[cfg(feature = "test-support")]
    fn line(&self) -> (HorizontalPosition, HorizontalPosition) {
        panic!("突破線の図形ではない")
    }
}

/// 試験用。円の図形でなければパニックする。
#[cfg(feature = "test-support")]
impl dyn Figure {
    pub fn center(&self) -> HorizontalPosition {
        self.circle().center()
    }

    /// 試験用。円の図形でなければパニックする。
    pub fn radius(&self) -> Distance {
        self.circle().radius()
    }

    /// 試験用。突破線でなければパニックする。
    pub fn endpoints(&self) -> (HorizontalPosition, HorizontalPosition) {
        self.line()
    }
}

/// 円の図形の JSON（中心と半径）。突破線以外の場合で使う。
pub(crate) fn circle_goal(kind: &WireName, area: Circle) -> Value {
    json!({
        "kind": kind.as_str(),
        "center": absolute(area.center()),
        "radiusM": number(Finite::or_zero(area.radius().get())),
    })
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
    pub fn new(
        position: HorizontalPosition,
        heading: Heading,
        depth: Depth,
        speed: Speed,
    ) -> OwnStart {
        OwnStart {
            position,
            heading,
            depth,
            speed,
        }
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

    pub fn name(&self) -> AreaName {
        self.name
    }

    pub fn objective(&self) -> ObjectiveText {
        self.objective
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
#[derive(Debug, Clone)]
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
    figure: Arc<dyn Figure>,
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
    pub figure: Arc<dyn Figure>,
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
        AreaSummary {
            id: self.id.clone(),
            name: self.name,
            objective: self.objective,
        }
    }

    pub fn terrain(&self) -> TerrainSpec {
        self.terrain
    }

    pub fn seed(&self) -> TerrainSeed {
        self.terrain.seed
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

    pub fn find_entity(&self, name: &PlacementName) -> Option<&Entity> {
        self.entities.iter().find(|e| e.name() == *name)
    }

    /// 試験用。名前が無ければパニックする（本番の経路は `find_entity`）。
    #[cfg(feature = "test-support")]
    pub fn entity(&self, name: PlacementName) -> Entity {
        self.find_entity(&name).cloned().expect("known entity name")
    }

    pub fn achievement_figure(&self) -> Arc<dyn Figure> {
        Arc::clone(&self.figure)
    }

    /// 試験用。浮上位置の図形を持たない海域ではパニックする。
    #[cfg(feature = "test-support")]
    pub fn surfacing_circle(&self) -> Circle {
        self.figure.surfacing()
    }

    /// 開始位置・配置と経路の点・図形・ポリニアの中心をすべて返す。
    pub fn all_positions(&self) -> Vec<HorizontalPosition> {
        let mut out: Vec<HorizontalPosition> = vec![self.own_start.position];
        for e in &self.entities {
            out.push(e.start());
            out.extend_from_slice(e.route().points());
        }
        out.extend(self.figure.points());
        out.extend(self.polynyas.iter().map(|p| p.center()));
        out
    }

    /// 不変条件のうち、地形の準備が前提にするものを確かめる。
    pub fn validate(&self) -> Result<(), DefinitionFault> {
        if self.terrain.shallowest >= self.terrain.deepest {
            return Err(DefinitionFault::DepthRangeInverted);
        }
        let half = AREA_SIDE_M.get() / 2.0;
        let inside =
            |p: &HorizontalPosition| p.east().get().abs() <= half && p.north().get().abs() <= half;
        self.all_positions()
            .into_iter()
            .find(|p| !inside(p))
            .map_or(Ok(()), |_| Err(DefinitionFault::PositionOutOfArea))?;
        self.polynyas
            .iter()
            .find(|p| p.radius().get() <= 0.0)
            .map_or(Ok(()), |_| Err(DefinitionFault::NonPositiveRadius))?;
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
    data::definitions()
        .iter()
        .map(AreaDefinition::summary)
        .collect()
}

/// 海域 ID から定義を引く。ID の完全一致だけで探す。
pub fn lookup(id: &AreaId) -> Option<AreaDefinition> {
    data::definitions().into_iter().find(|d| d.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::Finite;

    fn entity_kind_depth_rule_row(kind: EntityKind) -> DepthRule {
        match kind {
            EntityKind::CivilianTanker => DepthRule::Forbidden,
            EntityKind::EnemySurfaceShip => DepthRule::Forbidden,
            EntityKind::EnemyHelicopter => DepthRule::Forbidden,
            EntityKind::EnemySubmarine => DepthRule::Required,
            EntityKind::Iceberg => DepthRule::Forbidden,
        }
    }

    #[test]
    fn entity_kind_table_rows_match_each_kind() {
        assert_eq!(EntityKind::ALL.len(), DEPTH_RULES.len());
        for (i, kind) in EntityKind::ALL.iter().enumerate() {
            assert_eq!(*kind as usize, i);
            assert_eq!(kind.depth_rule(), entity_kind_depth_rule_row(*kind));
        }
    }

    #[test]
    fn terrain_shape_all_is_in_declaration_order() {
        for (i, shape) in TerrainShape::ALL.iter().enumerate() {
            assert_eq!(*shape as usize, i);
        }
    }

    #[test]
    fn validate_rejects_position_outside_area() {
        let mut d: AreaDefinition = data::definitions().remove(0);
        let outside = HorizontalPosition::new(
            Finite::new(3000.0).expect("有限"),
            Finite::new(0.0).expect("有限"),
        );
        d.own_start.position = outside;
        assert_eq!(d.validate(), Err(DefinitionFault::PositionOutOfArea));
    }

    #[test]
    fn validate_rejects_non_positive_radius() {
        let mut d: AreaDefinition = data::definitions().remove(2);
        let center = HorizontalPosition::new(
            Finite::new(0.0).expect("有限"),
            Finite::new(1500.0).expect("有限"),
        );
        d.polynyas[0] = Circle::new(center, Distance::from_const(0.0));
        assert_eq!(d.validate(), Err(DefinitionFault::NonPositiveRadius));
    }
}
