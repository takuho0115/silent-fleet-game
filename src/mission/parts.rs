//! R2 の各コンポーネントの準備と片付けの呼び出し口（3.4）。順序は C-11 が決め、中身は各コンポーネントが持つ。

use bevy::log::warn;
use bevy::prelude::*;

use crate::scenario::{self, AreaDefinition};
use crate::units::AreaId;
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

impl MissionParts for CoreParts {
    fn cleanup_part(&mut self, world: &mut World, part: PartKind) {
        match part {
            PartKind::Vessels => self.vessels.cleanup(),
            PartKind::Uqc => self.uqc.cleanup(),
            PartKind::Weapons => self.weapons.cleanup(),
            PartKind::Sonar => sonar::teardown(world),
            PartKind::OwnShip => submarine::teardown(world),
            PartKind::Acoustics => acoustics::teardown(world),
            PartKind::Ocean => ocean::teardown(world),
        }
    }

    fn prepare_part(&mut self, world: &mut World, part: PartKind, area: &AreaId) -> PrepareOutcome {
        let Some(definition) = scenario::lookup(area) else {
            warn!("mission: area definition missing for {part:?}");
            return PrepareOutcome::Skipped;
        };
        self.prepare_with(world, part, &definition)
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
        match part {
            PartKind::Ocean => {
                if ocean::prepare(world, definition).is_ok() {
                    PrepareOutcome::Prepared
                } else {
                    PrepareOutcome::Skipped
                }
            }
            PartKind::Acoustics => {
                acoustics::prepare(world);
                PrepareOutcome::Prepared
            }
            PartKind::OwnShip => {
                if submarine::prepare(world, Some(definition.own_start())).is_ok() {
                    PrepareOutcome::Prepared
                } else {
                    PrepareOutcome::Skipped
                }
            }
            PartKind::Sonar => {
                sonar::prepare(world);
                PrepareOutcome::Prepared
            }
            PartKind::Weapons => {
                self.weapons.prepare();
                PrepareOutcome::Prepared
            }
            PartKind::Uqc => {
                self.uqc.prepare();
                PrepareOutcome::Prepared
            }
            PartKind::Vessels => {
                self.vessels.prepare(definition);
                PrepareOutcome::Prepared
            }
        }
    }
}
