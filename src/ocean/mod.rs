//! C-03 海洋環境。海域定義から作った海の状態を Resource として持ち、位置から値を引かせる。
//!
//! 判定はしない。出来事も出さない。海洋環境が無いとき（準備の前・片付けの後・準備の中止）は
//! 照会側が `Option<Res<OceanEnvironment>>` で扱い、ここにダミーの値は置かない（RL-05、SE-11）。
//! 出典: `docs/detailed-design/ocean-scenario.md` 2.3。

#[cfg(feature = "test-support")]
pub mod testing;

use bevy::log::error;
use bevy::prelude::*;
use bevy_rapier3d::prelude::RigidBody;

use crate::scenario::{AreaDefinition, Current, DefinitionFault, Polynya, Thermocline};
use crate::terrain::heightfield::Heightfield;
use crate::terrain::{Seabed, seabed_collider};
pub use crate::units::LayerStrength;
pub use crate::units::LayerStrength as ThermoclineStrength;
use crate::units::{AreaId, Containment, Depth, Gate, HorizontalPosition};

/// 準備が中止された理由（SE-11）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepareFault {
    InvalidDefinition(DefinitionFault),
}

/// 海洋環境。1 任務に 1 つだけ存在する。
#[derive(Resource, Debug)]
pub struct OceanEnvironment {
    area_id: AreaId,
    grid: Heightfield,
    thermocline: Thermocline,
    current: Option<Current>,
    ice_underside: Option<Depth>,
    polynyas: Vec<Polynya>,
}

impl OceanEnvironment {
    pub fn area_id(&self) -> &AreaId {
        &self.area_id
    }

    /// 高さの格子の読み取り専用の参照（RL-12）。
    pub fn grid(&self) -> &Heightfield {
        &self.grid
    }

    /// IF-03-03。範囲の外は最も近い端の値。
    pub fn seabed_depth(&self, position: HorizontalPosition) -> Depth {
        self.grid.depth_at(position)
    }

    /// IF-03-04。氷盤が無い海域、またはポリニアの中（境界の上を含む）は「なし」。
    pub fn ice_underside(&self, position: HorizontalPosition) -> Option<Depth> {
        let underside: Depth = self.ice_underside?;
        self.polynyas
            .iter()
            .find_map(|p| inside_only(p.contains_inclusive(position)))
            .map_or(Some(underside), |_| None)
    }

    /// IF-03-05。海域で一様。
    pub fn thermocline(&self) -> Thermocline {
        self.thermocline
    }

    /// IF-03-06。位置によらず一様。無い海域は「なし」。
    pub fn current(&self, _position: HorizontalPosition) -> Option<Current> {
        self.current
    }
}

/// IF-03-01 準備。前の海洋環境が残っていれば先に片付ける。
/// 定義が不変条件を満たさないときは、海洋環境を作らずに中止する（パニックしない）。
pub fn prepare(world: &mut World, definition: &AreaDefinition) -> Result<(), PrepareFault> {
    teardown(world);
    definition.validate().map_err(|fault| {
        error!("ocean prepare aborted: {fault:?}");
        PrepareFault::InvalidDefinition(fault)
    })?;
    let grid: Heightfield = Heightfield::generate(&definition.terrain());
    world.spawn((
        Seabed,
        RigidBody::Fixed,
        seabed_collider(&grid),
        Transform::IDENTITY,
    ));
    world.insert_resource(OceanEnvironment {
        area_id: definition.id().clone(),
        grid,
        thermocline: definition.thermocline(),
        current: definition.current(),
        ice_underside: definition.ice().map(|i| i.underside()),
        polynyas: definition.polynyas(),
    });
    Ok(())
}

/// 範囲の内側（境界の上を含む）なら `Some`。宣言順の添字で引く（`Inside` が 0）。
fn inside_only(containment: Containment) -> Option<()> {
    containment.gate()
}

/// IF-03-02 片付け。海洋環境が無くても何もしない。
pub fn teardown(world: &mut World) {
    world.remove_resource::<OceanEnvironment>();
    let seabeds: Vec<Entity> = world
        .query_filtered::<Entity, With<Seabed>>()
        .iter(world)
        .collect();
    for entity in seabeds {
        world.despawn(entity);
    }
}
