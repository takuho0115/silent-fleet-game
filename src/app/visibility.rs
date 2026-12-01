//! F7 の艦艇の外観。種別から外観を決め、霧の見通しの距離（FogVisibility）を超えて遠いものは描かない（C-18、RL-03 細目）。
//! 探知していない艦艇が映像に出ないことと、数が多いときの性能のためである。

use bevy::prelude::*;

use super::bodies::VesselBody;
use crate::camera::{MainCamera, fog_visibility};
use crate::effects::vessel_look::VesselLook;
use crate::units::{Containment, FogVisibility};
use crate::vessels::VesselMark;

/// 印の宣言順の添字で引く外観。自艦は専用の外観を持つので `None`。
const LOOK_TABLE: [Option<VesselLook>; 6] = [
    Some(VesselLook::EnemySurfaceShip),
    Some(VesselLook::EnemyHelicopter),
    Some(VesselLook::EnemySubmarine),
    Some(VesselLook::MerchantTanker),
    Some(VesselLook::Iceberg),
    None,
];

/// C-06 の印から外観を決める。自艦は専用の外観を持つので対象にしない。
pub fn look_of(mark: VesselMark) -> Option<VesselLook> {
    LOOK_TABLE[mark as usize]
}

/// 見通しの距離の内側か。ちょうどの距離は描く。
pub fn within_fog(viewer: Vec3, at: Vec3, range: FogVisibility) -> Containment {
    if viewer.distance(at) <= range.get() {
        Containment::Inside
    } else {
        Containment::Outside
    }
}

/// カメラから霧の見通しの距離を超える艦艇の外観を隠し、内側に戻ったものは再び表示する。
/// カメラが無いとき（SE-11）は切り替えない。
pub fn hide_beyond_fog(
    camera: Query<&Transform, (With<MainCamera>, Without<VesselBody>)>,
    mut bodies: Query<(&Transform, &mut Visibility), With<VesselBody>>,
) {
    // カメラが無ければ切り替えない（SE-11）。
    camera.single().ok().into_iter().for_each(|viewer| {
        let range: FogVisibility = fog_visibility();
        for (transform, mut visibility) in &mut bodies {
            let wanted: Containment = within_fog(viewer.translation, transform.translation, range);
            visibility.set_if_neq(CONTAINMENT_VISIBILITY[wanted as usize]);
        }
    });
}

/// 霧の内外ごとの見せ方（宣言順の添字で引く。内側は見せる）。
const CONTAINMENT_VISIBILITY: [Visibility; 2] = [Visibility::Inherited, Visibility::Hidden];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::VesselId;

    fn range() -> FogVisibility {
        FogVisibility::from_raw_clamped(800.0)
    }

    // AC-branching-01 BR-01: 外観の表は、印の宣言順の添字と同じ長さ。値ごとの期待する行は網羅の match で書く
    #[test]
    fn look_table_has_one_row_per_mark_in_declaration_order() {
        assert_eq!(VesselMark::ALL.len(), LOOK_TABLE.len());
        for (index, mark) in VesselMark::ALL.into_iter().enumerate() {
            assert_eq!(mark as usize, index);
        }
    }

    #[test]
    fn look_table_row_matches_each_mark() {
        for mark in VesselMark::ALL {
            let expected: Option<VesselLook> = match mark {
                VesselMark::EnemySurfaceShip => Some(VesselLook::EnemySurfaceShip),
                VesselMark::EnemyHelicopter => Some(VesselLook::EnemyHelicopter),
                VesselMark::EnemySubmarine => Some(VesselLook::EnemySubmarine),
                VesselMark::MerchantShip => Some(VesselLook::MerchantTanker),
                VesselMark::Iceberg => Some(VesselLook::Iceberg),
                VesselMark::OwnShip => None,
            };
            assert_eq!(look_of(mark), expected, "{mark:?}");
        }
    }

    #[test]
    fn every_vessel_mark_but_own_ship_has_a_look() {
        assert_eq!(
            look_of(VesselMark::EnemySurfaceShip),
            Some(VesselLook::EnemySurfaceShip)
        );
        assert_eq!(
            look_of(VesselMark::EnemyHelicopter),
            Some(VesselLook::EnemyHelicopter)
        );
        assert_eq!(
            look_of(VesselMark::EnemySubmarine),
            Some(VesselLook::EnemySubmarine)
        );
        assert_eq!(
            look_of(VesselMark::MerchantShip),
            Some(VesselLook::MerchantTanker)
        );
        assert_eq!(look_of(VesselMark::Iceberg), Some(VesselLook::Iceberg));
        assert_eq!(look_of(VesselMark::OwnShip), None);
    }

    // 霧の内外と見せ方の表（内側は見せ、外側は隠す）。
    #[test]
    fn fog_containment_maps_to_the_expected_visibility() {
        for containment in [Containment::Inside, Containment::Outside] {
            let expected: Visibility = match containment {
                Containment::Inside => Visibility::Inherited,
                Containment::Outside => Visibility::Hidden,
            };
            assert_eq!(
                CONTAINMENT_VISIBILITY[containment as usize], expected,
                "{containment:?}"
            );
        }
    }

    #[test]
    fn fog_boundary_is_inclusive() {
        let origin: Vec3 = Vec3::ZERO;
        assert_eq!(
            within_fog(origin, Vec3::new(800.0, 0.0, 0.0), range()),
            Containment::Inside
        );
        assert_eq!(
            within_fog(origin, Vec3::new(800.1, 0.0, 0.0), range()),
            Containment::Outside
        );
    }

    #[test]
    fn bodies_beyond_the_fog_are_hidden_and_return_when_close() {
        let mut app: App = App::new();
        app.add_systems(Update, hide_beyond_fog);
        app.world_mut()
            .spawn((MainCamera, Transform::from_xyz(0.0, 0.0, 0.0)));
        let id: VesselId = VesselId::new(1).expect("1 は 1 以上");
        let near: Entity = app
            .world_mut()
            .spawn((
                VesselBody { id },
                Transform::from_xyz(300.0, 0.0, 0.0),
                Visibility::default(),
            ))
            .id();
        let far: Entity = app
            .world_mut()
            .spawn((
                VesselBody { id },
                Transform::from_xyz(2000.0, 0.0, 0.0),
                Visibility::default(),
            ))
            .id();
        app.update();
        assert_eq!(
            *app.world().get::<Visibility>(near).expect("near"),
            Visibility::Inherited
        );
        assert_eq!(
            *app.world().get::<Visibility>(far).expect("far"),
            Visibility::Hidden
        );
        app.world_mut()
            .get_mut::<Transform>(far)
            .expect("far")
            .translation = Vec3::new(500.0, 0.0, 0.0);
        app.update();
        assert_eq!(
            *app.world().get::<Visibility>(far).expect("far"),
            Visibility::Inherited
        );
    }
}
