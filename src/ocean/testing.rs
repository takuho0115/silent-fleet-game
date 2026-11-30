//! C-03 の試験用ハーネス（feature `test-support`）。ECS の World を持ち、準備・照会・片付けを呼ぶ。
//! 位置は試験が (東, 北) の f32 で渡す。

use bevy::prelude::*;
use bevy_rapier3d::prelude::Collider;

use super::{prepare, teardown, OceanEnvironment};
use crate::scenario::{AreaDefinition, Current, Thermocline};
use crate::terrain::heightfield::Heightfield;
use crate::terrain::Seabed;
use crate::units::{AreaId, Finite, HorizontalPosition};

/// 格子の読み取り専用の見え方。
pub struct GridView {
    samples: usize, // primitive-ok: 試験用の値
}

impl GridView {
    pub fn samples_per_side(&self) -> usize { // primitive-ok: 試験用の値
        self.samples
    }
}

pub struct OceanHarness {
    world: World,
}

fn at(east: f32, north: f32) -> Option<HorizontalPosition> { // primitive-ok: 試験用の値
    Some(HorizontalPosition::new(Finite::new(east).ok()?, Finite::new(north).ok()?))
}

impl OceanHarness {
    pub fn empty() -> OceanHarness {
        OceanHarness { world: World::new() }
    }

    pub fn prepared(definition: &AreaDefinition) -> OceanHarness {
        OceanHarness::prepare_result(definition)
    }

    /// 準備を呼ぶ。定義が不変条件を破るときは海洋環境が作られない。
    pub fn prepare_result(definition: &AreaDefinition) -> OceanHarness {
        let mut h: OceanHarness = OceanHarness::empty();
        let _ = prepare(&mut h.world, definition);
        h
    }

    pub fn prepare_again(&mut self, definition: &AreaDefinition) {
        let _ = prepare(&mut self.world, definition);
    }

    pub fn teardown(&mut self) {
        teardown(&mut self.world);
    }

    fn env(&self) -> Option<&OceanEnvironment> {
        self.world.get_resource::<OceanEnvironment>()
    }

    pub fn environment_count(&self) -> usize { // primitive-ok: 試験用の値
        usize::from(self.env().is_some())
    }

    pub fn area_id(&self) -> Option<AreaId> {
        self.env().map(|e| e.area_id().clone())
    }

    pub fn seabed_at_opt(&self, east: f32, north: f32) -> Option<f32> { // primitive-ok: 試験用の値
        Some(self.env()?.seabed_depth(at(east, north)?).get())
    }

    /// 海洋環境が無いときは NaN で返さず、試験の側が `seabed_at_opt` を使う。
    pub fn seabed_at(&mut self, east: f32, north: f32) -> f32 { // primitive-ok: 試験用の値
        self.seabed_at_opt(east, north).expect("environment prepared")
    }

    pub fn ice_underside_opt(&self, east: f32, north: f32) -> Option<f32> { // primitive-ok: 試験用の値
        Some(self.env()?.ice_underside(at(east, north)?)?.get())
    }

    pub fn ice_underside_at(&mut self, east: f32, north: f32) -> Option<f32> { // primitive-ok: 試験用の値
        self.ice_underside_opt(east, north)
    }

    pub fn thermocline_opt(&self) -> Option<Thermocline> {
        Some(self.env()?.thermocline())
    }

    pub fn thermocline(&mut self) -> Option<Thermocline> {
        self.thermocline_opt()
    }

    pub fn thermocline_at(&mut self, _east: f32, _north: f32) -> Option<Thermocline> { // primitive-ok: 試験用の値
        self.thermocline_opt()
    }

    pub fn current_opt(&self, east: f32, north: f32) -> Option<Current> { // primitive-ok: 試験用の値
        self.env()?.current(at(east, north)?)
    }

    pub fn current_at(&mut self, east: f32, north: f32) -> Option<Current> { // primitive-ok: 試験用の値
        self.current_opt(east, north)
    }

    pub fn grid_checksum(&self) -> u64 { // primitive-ok: 試験用の値
        self.env().map(|e| e.grid().checksum()).unwrap_or_default()
    }

    pub fn grid_view(&self) -> GridView {
        GridView { samples: self.env().map(|e| Heightfield::samples(e.grid())).unwrap_or_default() }
    }

    pub fn seabed_entity_count(&self) -> usize { // primitive-ok: 試験用の値
        self.world.iter_entities().filter(|e| e.contains::<Seabed>()).count()
    }

    pub fn seabed_entity_has_marker(&self) -> bool { // primitive-ok: 試験用の値
        self.world.iter_entities().any(|e| e.contains::<Seabed>() && e.contains::<Collider>())
    }

    /// 印の付いていない衝突形状（氷盤など）の数。氷盤に衝突形状は持たせない。
    pub fn ice_collider_count(&self) -> usize { // primitive-ok: 試験用の値
        self.world.iter_entities().filter(|e| e.contains::<Collider>() && !e.contains::<Seabed>()).count()
    }
}
