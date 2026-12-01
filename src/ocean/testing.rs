//! C-03 の試験用ハーネス（feature `test-support`）。ECS の World を持ち、準備・照会・片付けを呼ぶ。
//! 位置は `HorizontalPosition` で渡す（東・北）。

use bevy::prelude::*;
use bevy_rapier3d::prelude::Collider;

use super::{OceanEnvironment, prepare, teardown};
use crate::scenario::{AreaDefinition, Current, Thermocline};
use crate::terrain::Seabed;
use crate::units::{AreaId, Count, Depth, GridChecksum, HorizontalPosition, Presence};

/// 格子の読み取り専用の見え方。
pub struct GridView {
    samples: Count,
}

impl GridView {
    pub fn samples_per_side(&self) -> Count {
        self.samples
    }
}

pub struct OceanHarness {
    world: World,
}

impl OceanHarness {
    pub fn empty() -> OceanHarness {
        OceanHarness {
            world: World::new(),
        }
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

    pub fn environment_count(&self) -> Count {
        Count::of_len(usize::from(self.env().is_some()))
    }

    pub fn area_id(&self) -> Option<AreaId> {
        self.env().map(|e| e.area_id().clone())
    }

    pub fn seabed_at_opt(&self, position: HorizontalPosition) -> Option<Depth> {
        Some(self.env()?.seabed_depth(position))
    }

    /// 海洋環境が無いときは NaN で返さず、試験の側が `seabed_at_opt` を使う。
    pub fn seabed_at(&mut self, position: HorizontalPosition) -> Depth {
        self.seabed_at_opt(position).expect("environment prepared")
    }

    pub fn ice_underside_opt(&self, position: HorizontalPosition) -> Option<Depth> {
        self.env()?.ice_underside(position)
    }

    pub fn ice_underside_at(&mut self, position: HorizontalPosition) -> Option<Depth> {
        self.ice_underside_opt(position)
    }

    pub fn thermocline_opt(&self) -> Option<Thermocline> {
        Some(self.env()?.thermocline())
    }

    pub fn thermocline(&mut self) -> Option<Thermocline> {
        self.thermocline_opt()
    }

    pub fn thermocline_at(&mut self, _position: HorizontalPosition) -> Option<Thermocline> {
        self.thermocline_opt()
    }

    pub fn current_opt(&self, position: HorizontalPosition) -> Option<Current> {
        self.env()?.current(position)
    }

    pub fn current_at(&mut self, position: HorizontalPosition) -> Option<Current> {
        self.current_opt(position)
    }

    pub fn grid_checksum(&self) -> GridChecksum {
        self.env()
            .map(|e| e.grid().checksum())
            .unwrap_or(GridChecksum::new(0))
    }

    pub fn grid_view(&self) -> GridView {
        let samples = self
            .env()
            .map(|e| e.grid().samples().get())
            .unwrap_or_default();
        GridView {
            samples: Count::of_len(samples),
        }
    }

    pub fn seabed_entity_count(&self) -> Count {
        Count::of_len(
            self.world
                .iter_entities()
                .filter(|e| e.contains::<Seabed>())
                .count(),
        )
    }

    pub fn seabed_entity_has_marker(&self) -> Presence {
        let found = self
            .world
            .iter_entities()
            .any(|e| e.contains::<Seabed>() && e.contains::<Collider>());
        if found {
            Presence::Present
        } else {
            Presence::Absent
        }
    }

    /// 印の付いていない衝突形状（氷盤など）の数。氷盤に衝突形状は持たせない。
    pub fn ice_collider_count(&self) -> Count {
        Count::of_len(
            self.world
                .iter_entities()
                .filter(|e| e.contains::<Collider>() && !e.contains::<Seabed>())
                .count(),
        )
    }
}
