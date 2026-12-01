//! F7 の艦艇の外観。種別から外観を決め、霧の見通しの距離（FogVisibility）を超えて遠いものは描かない（C-18、RL-03 細目）。
//! 探知していない艦艇が映像に出ないことと、数が多いときの性能のためである。

use bevy::prelude::*;

use super::bodies::VesselBody;
use crate::camera::{MainCamera, fog_visibility};
use crate::effects::vessel_look::VesselLook;
use crate::units::{Containment, FogVisibility};
use crate::vessels::{VesselKind, VesselMark};

/// C-06 の印から外観を決める。自艦は専用の外観を持つので対象にしない。
pub fn look_of(mark: VesselMark) -> Option<VesselLook> {
    match mark {
        VesselMark::Enemy(VesselKind::SurfaceShip) => Some(VesselLook::EnemySurfaceShip),
        VesselMark::Enemy(VesselKind::AntiSubmarineHelicopter) => Some(VesselLook::EnemyHelicopter),
        VesselMark::Enemy(VesselKind::EnemySubmarine) => Some(VesselLook::EnemySubmarine),
        VesselMark::MerchantShip => Some(VesselLook::MerchantTanker),
        VesselMark::Iceberg => Some(VesselLook::Iceberg),
        VesselMark::OwnShip => None,
    }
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
    let Ok(viewer) = camera.single() else {
        return;
    };
    let range: FogVisibility = fog_visibility();
    for (transform, mut visibility) in &mut bodies {
        let wanted: Visibility = match within_fog(viewer.translation, transform.translation, range)
        {
            Containment::Inside => Visibility::Inherited,
            Containment::Outside => Visibility::Hidden,
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::VesselId;

    fn range() -> FogVisibility {
        FogVisibility::from_raw_clamped(800.0)
    }

    #[test]
    fn every_vessel_mark_but_own_ship_has_a_look() {
        assert_eq!(
            look_of(VesselMark::Enemy(VesselKind::SurfaceShip)),
            Some(VesselLook::EnemySurfaceShip)
        );
        assert_eq!(
            look_of(VesselMark::Enemy(VesselKind::AntiSubmarineHelicopter)),
            Some(VesselLook::EnemyHelicopter)
        );
        assert_eq!(
            look_of(VesselMark::Enemy(VesselKind::EnemySubmarine)),
            Some(VesselLook::EnemySubmarine)
        );
        assert_eq!(
            look_of(VesselMark::MerchantShip),
            Some(VesselLook::MerchantTanker)
        );
        assert_eq!(look_of(VesselMark::Iceberg), Some(VesselLook::Iceberg));
        assert_eq!(look_of(VesselMark::OwnShip), None);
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
