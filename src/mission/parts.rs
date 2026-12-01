//! R2 の各コンポーネントの準備と片付けの呼び出し口（3.4）。順序は C-11 が決め、中身は各コンポーネントが持つ。

use bevy::log::warn;
use bevy::prelude::*;

use crate::scenario::{self, AreaDefinition};
use crate::units::{AreaId, Gate, impl_gate};
use crate::uqc::Uqc;
use crate::vessels::Vessels;
use crate::weapons::Weapons;
use crate::{acoustics, ocean, sonar, submarine};

/// 準備と片付けの対象。C-10 は C-11 が直接呼ぶので、ここには含めない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Ocean,
    Acoustics,
    OwnShip,
    Sonar,
    Weapons,
    Uqc,
    Vessels,
}

/// 片付けの順（外側から内側）。C-10 の次から。
pub const CLEANUP_ORDER: [PartKind; 7] = [
    PartKind::Vessels,
    PartKind::Uqc,
    PartKind::Weapons,
    PartKind::Sonar,
    PartKind::OwnShip,
    PartKind::Acoustics,
    PartKind::Ocean,
];

/// 準備の順（内側から外側）。C-10 は最後に C-11 が呼ぶ。
pub const PREPARE_ORDER: [PartKind; 7] = [
    PartKind::Ocean,
    PartKind::Acoustics,
    PartKind::OwnShip,
    PartKind::Sonar,
    PartKind::Weapons,
    PartKind::Uqc,
    PartKind::Vessels,
];

/// 準備の結果。海域の定義を引けなかったときは、そのコンポーネントの準備を飛ばして続ける（SE-11）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepareOutcome {
    Prepared,
    Skipped,
}

impl_gate!(PrepareOutcome, [None, Some(())]);

impl PrepareOutcome {
    /// 準備が中止されたときだけ `Some` にする。
    pub fn skipped(self) -> Option<()> {
        self.gate()
    }
}

pub trait MissionParts {
    fn cleanup_part(&mut self, world: &mut World, part: PartKind);
    fn prepare_part(&mut self, world: &mut World, part: PartKind, area: &AreaId) -> PrepareOutcome;
}

/// 実体にならない R2 の状態（C-06・C-08・C-09）の置き場。
#[derive(Resource, Debug, Default)]
pub struct CoreParts {
    pub weapons: Weapons,
    pub vessels: Vessels,
    pub uqc: Uqc,
}

/// 片付けの関数の型。
type CleanupFn = fn(&mut CoreParts, &mut World);

/// 準備の関数の型。
type PrepareFn = fn(&mut CoreParts, &mut World, &AreaDefinition) -> PrepareOutcome;

// 以下の 2 つの表は `PartKind` の宣言順（`part as usize`）で引く。並びを変えるときは両方を揃える。

const CLEANUP: [CleanupFn; 7] = [
    cleanup_ocean,
    cleanup_acoustics,
    cleanup_own_ship,
    cleanup_sonar,
    cleanup_weapons,
    cleanup_uqc,
    cleanup_vessels,
];

const PREPARE: [PrepareFn; 7] = [
    prepare_ocean,
    prepare_acoustics,
    prepare_own_ship,
    prepare_sonar,
    prepare_weapons,
    prepare_uqc,
    prepare_vessels,
];

fn cleanup_ocean(_: &mut CoreParts, world: &mut World) {
    ocean::teardown(world)
}

fn cleanup_acoustics(_: &mut CoreParts, world: &mut World) {
    acoustics::teardown(world)
}

fn cleanup_own_ship(_: &mut CoreParts, world: &mut World) {
    submarine::teardown(world)
}

fn cleanup_sonar(_: &mut CoreParts, world: &mut World) {
    sonar::teardown(world)
}

fn cleanup_weapons(core: &mut CoreParts, _: &mut World) {
    core.weapons.cleanup()
}

fn cleanup_uqc(core: &mut CoreParts, _: &mut World) {
    core.uqc.cleanup()
}

fn cleanup_vessels(core: &mut CoreParts, _: &mut World) {
    core.vessels.cleanup()
}

fn prepare_ocean(
    _: &mut CoreParts,
    world: &mut World,
    definition: &AreaDefinition,
) -> PrepareOutcome {
    ocean::prepare(world, definition).map_or(PrepareOutcome::Skipped, |_| PrepareOutcome::Prepared)
}

fn prepare_acoustics(_: &mut CoreParts, world: &mut World, _: &AreaDefinition) -> PrepareOutcome {
    acoustics::prepare(world);
    PrepareOutcome::Prepared
}

fn prepare_own_ship(
    _: &mut CoreParts,
    world: &mut World,
    definition: &AreaDefinition,
) -> PrepareOutcome {
    submarine::prepare(world, Some(definition.own_start()))
        .map_or(PrepareOutcome::Skipped, |_| PrepareOutcome::Prepared)
}

fn prepare_sonar(_: &mut CoreParts, world: &mut World, _: &AreaDefinition) -> PrepareOutcome {
    sonar::prepare(world);
    PrepareOutcome::Prepared
}

fn prepare_weapons(core: &mut CoreParts, _: &mut World, _: &AreaDefinition) -> PrepareOutcome {
    core.weapons.prepare();
    PrepareOutcome::Prepared
}

fn prepare_uqc(core: &mut CoreParts, _: &mut World, _: &AreaDefinition) -> PrepareOutcome {
    core.uqc.prepare();
    PrepareOutcome::Prepared
}

fn prepare_vessels(
    core: &mut CoreParts,
    _: &mut World,
    definition: &AreaDefinition,
) -> PrepareOutcome {
    core.vessels.prepare(definition);
    PrepareOutcome::Prepared
}

impl MissionParts for CoreParts {
    fn cleanup_part(&mut self, world: &mut World, part: PartKind) {
        CLEANUP[part as usize](self, world)
    }

    fn prepare_part(&mut self, world: &mut World, part: PartKind, area: &AreaId) -> PrepareOutcome {
        scenario::lookup(area)
            .map(|definition| self.prepare_with(world, part, &definition))
            .unwrap_or_else(|| {
                warn!("mission: area definition missing for {part:?}");
                PrepareOutcome::Skipped
            })
    }
}

impl CoreParts {
    /// 引いた定義で 1 つの準備を行う。準備が中止されたときは `Skipped`。
    pub fn prepare_with(
        &mut self,
        world: &mut World,
        part: PartKind,
        definition: &AreaDefinition,
    ) -> PrepareOutcome {
        PREPARE[part as usize](self, world, definition)
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    /// `PartKind` の全部の値（宣言順）。表の添字と長さを確かめる。
    const ALL: [PartKind; 7] = [
        PartKind::Ocean,
        PartKind::Acoustics,
        PartKind::OwnShip,
        PartKind::Sonar,
        PartKind::Weapons,
        PartKind::Uqc,
        PartKind::Vessels,
    ];

    #[test]
    fn part_index_follows_declaration_order_and_table_length() {
        assert_eq!(ALL.len(), CLEANUP.len());
        assert_eq!(ALL.len(), PREPARE.len());
        for (i, part) in ALL.iter().enumerate() {
            assert_eq!(*part as usize, i);
        }
    }

    #[test]
    fn skipped_is_only_the_second_outcome() {
        assert_eq!(PrepareOutcome::Prepared.skipped(), None);
        assert_eq!(PrepareOutcome::Skipped.skipped(), Some(()));
    }
}
