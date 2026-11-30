//! マリンスノー・気泡・キャビテーションの実体。
//! 粒の位置は「効果の時計」と種から決まる。一時停止中は時計が進まず、粒も止まる。

use bevy::prelude::*;

use super::motion::{
    bubble_emission_per_s, cavitation_amount, hash01, marine_snow_count, marine_snow_size_m, rise_bubble, wrap_around,
};
use super::{backend_of, EffectClock, EffectSettings};
use crate::app::ActiveBackend;
use crate::camera::MainCamera;
use crate::submarine::{OwnShip, OwnShipState};

/// マリンスノーの箱の半分の幅（水平）と高さ。カメラの周りを巡回する。
const SNOW_HALF_XZ_M: f32 = 70.0; // primitive-ok: 初期値
const SNOW_HALF_Y_M: f32 = 40.0; // primitive-ok: 初期値
const SNOW_SINK_MPS: f32 = 0.08; // primitive-ok: 初期値
const SNOW_POOL: usize = 1500; // primitive-ok: 設計の上限
const BUBBLE_POOL: usize = 600; // primitive-ok: 設計の上限
const CAVITATION_POOL: usize = 400; // primitive-ok: 設計の上限
/// 艦尾の位置（艦の中心から後ろへ。全長 110 m の半分とプロペラまで）。
const STERN_OFFSET_M: f32 = 58.0; // primitive-ok: 艦の寸法
/// 翼端渦の半径（m）。
const TIP_VORTEX_RADIUS_M: f32 = 3.2; // primitive-ok: 艦の寸法
const CAVITATION_RISE_MPS: f32 = 0.7; // primitive-ok: 初期値
const CAVITATION_LIFE_S: f32 = 1.5; // primitive-ok: 初期値

#[derive(Component)]
pub(super) struct MarineSnow {
    index: u32, // primitive-ok: 乱数の種
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BubbleKind {
    Trail,
    Cavitation,
}

/// 気泡 1 粒の状態。待機中は見えず、上昇中だけ位置を持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
enum BubbleState {
    Idle,
    Rising { position: Vec3, velocity: Vec3, age: f32, life: f32, size: f32 }, // primitive-ok: 計算の途中
}

#[derive(Component)]
pub(super) struct Bubble {
    kind: BubbleKind,
    slot: usize, // primitive-ok: 添字
    state: BubbleState,
}

fn heading_direction(deg: f32) -> Vec3 { // primitive-ok: 計算の途中
    let rad: f32 = deg.to_radians(); // primitive-ok: 計算の途中
    Vec3::new(rad.sin(), 0.0, -rad.cos())
}

/// 粒の実体を最大数ぶん作る。見せる数は毎フレーム品質と深度で決める。
pub(super) fn spawn_pools(
    mut commands: Commands,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    let (Some(mut meshes), Some(mut materials)) = (meshes, materials) else {
        return;
    };
    let unit: Handle<Mesh> = meshes.add(Sphere::new(0.5).mesh().uv(6, 4));
    let snow: Handle<StandardMaterial> = materials.add(StandardMaterial {
        base_color: Color::linear_rgba(0.9, 0.95, 1.0, 0.55),
        unlit: true,
        alpha_mode: AlphaMode::Add,
        ..default()
    });
    let bubble: Handle<StandardMaterial> = materials.add(StandardMaterial {
        base_color: Color::linear_rgba(0.8, 0.92, 1.0, 0.22),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    for index in 0..SNOW_POOL {
        commands.spawn((
            MarineSnow { index: index as u32 },
            Mesh3d(unit.clone()),
            MeshMaterial3d(snow.clone()),
            Transform::default(),
            Visibility::Hidden,
        ));
    }
    for (kind, count) in [(BubbleKind::Trail, BUBBLE_POOL), (BubbleKind::Cavitation, CAVITATION_POOL)] {
        for slot in 0..count {
            commands.spawn((
                Bubble { kind, slot, state: BubbleState::Idle },
                Mesh3d(unit.clone()),
                MeshMaterial3d(bubble.clone()),
                Transform::default(),
                Visibility::Hidden,
            ));
        }
    }
}

pub(super) fn update_marine_snow(
    effects: Res<EffectClock>,
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    camera: Query<&Transform, (With<MainCamera>, Without<MarineSnow>)>,
    mut snow: Query<(&MarineSnow, &mut Transform, &mut Visibility)>,
) {
    let Ok(eye) = camera.single() else {
        return;
    };
    let center: Vec3 = eye.translation;
    if !center.is_finite() {
        return;
    }
    let profile = settings.profile(backend_of(backend.as_deref()));
    let Some(depth) = crate::camera::depth_at(center.y) else {
        return;
    };
    let active: usize = marine_snow_count(depth, profile.marine_snow_max); // primitive-ok: 個数
    let sink: f32 = effects.running_secs * SNOW_SINK_MPS; // primitive-ok: 計算の途中
    for (particle, mut transform, mut visibility) in &mut snow {
        if particle.index as usize >= active {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        let seed: u32 = particle.index; // primitive-ok: 乱数の種
        let sway: f32 = (effects.running_secs * 0.3 + hash01(seed, 7) * std::f32::consts::TAU).sin() * 0.4; // primitive-ok: 計算の途中
        let base: Vec3 = Vec3::new(
            (hash01(seed, 1) * 2.0 - 1.0) * SNOW_HALF_XZ_M * 40.0,
            (hash01(seed, 2) * 2.0 - 1.0) * SNOW_HALF_Y_M * 40.0,
            (hash01(seed, 3) * 2.0 - 1.0) * SNOW_HALF_XZ_M * 40.0,
        );
        let wandering: Vec3 = base + Vec3::new(sway, -sink, -sway);
        let position: Vec3 = Vec3::new(
            wrap_around(wandering.x, center.x, SNOW_HALF_XZ_M),
            wrap_around(wandering.y, center.y, SNOW_HALF_Y_M),
            wrap_around(wandering.z, center.z, SNOW_HALF_XZ_M),
        );
        transform.translation = position;
        transform.scale = Vec3::splat(marine_snow_size_m(position.distance(center)));
        // 海面より上には出さない。
        let shown: Visibility = if position.y < 0.0 { Visibility::Inherited } else { Visibility::Hidden };
        visibility.set_if_neq(shown);
    }
}

pub(super) fn update_bubbles(
    effects: Res<EffectClock>,
    settings: Res<EffectSettings>,
    backend: Option<Res<ActiveBackend>>,
    ship: Query<&OwnShipState, With<OwnShip>>,
    mut bubbles: Query<(&mut Bubble, &mut Transform, &mut Visibility)>,
    mut carry: Local<(f32, f32)>, // primitive-ok: 端数の持ち越し
    mut counter: Local<u32>,      // primitive-ok: 乱数の種
) {
    let dt: f32 = effects.step_secs; // primitive-ok: 計算の途中
    if dt <= 0.0 {
        return;
    }
    let profile = settings.profile(backend_of(backend.as_deref()));
    let emission = ship.single().ok().map(|state| {
        let position = state.position().horizontal();
        let heading: Vec3 = heading_direction(state.heading().get());
        let center: Vec3 = Vec3::new(position.east().get(), -state.depth().get(), -position.north().get());
        let stern: Vec3 = center - heading * STERN_OFFSET_M;
        let trail: f32 = bubble_emission_per_s(state.speed(), state.mode()); // primitive-ok: 計算の途中
        let cavitation: f32 = cavitation_amount(state.speed(), state.depth(), state.mode()).get() // primitive-ok: 計算の途中
            * profile.cavitation_max as f32
            / CAVITATION_LIFE_S;
        (stern, heading, trail, cavitation)
    });
    let (stern, heading, trail_rate, cavitation_rate) = match emission {
        Some((s, h, t, c)) if s.is_finite() => (Some(s), h, t, c),
        _ => (None, Vec3::NEG_Z, 0.0, 0.0),
    };
    carry.0 += trail_rate * dt;
    carry.1 += cavitation_rate * dt;
    let sideways: Vec3 = Vec3::Y.cross(heading).normalize_or_zero();

    for (mut bubble, mut transform, mut visibility) in &mut bubbles {
        let limit: usize = match bubble.kind { // primitive-ok: 個数
            BubbleKind::Trail => profile.bubble_max,
            BubbleKind::Cavitation => profile.cavitation_max,
        };
        if let BubbleState::Rising { position, velocity, age, life, size } = bubble.state {
            let aged: f32 = age + dt; // primitive-ok: 計算の途中
            let drag: f32 = (1.0 - 1.5 * dt).clamp(0.0, 1.0); // primitive-ok: 計算の途中
            let slowed: Vec3 = Vec3::new(velocity.x * drag, velocity.y, velocity.z * drag);
            match rise_bubble(position.y, slowed.y, dt) {
                Some(next) if bubble.slot < limit && aged < life => {
                    bubble.state = BubbleState::Rising {
                        position: Vec3::new(position.x + slowed.x * dt, next, position.z + slowed.z * dt),
                        velocity: slowed,
                        age: aged,
                        life,
                        size,
                    };
                }
                _ => bubble.state = BubbleState::Idle,
            }
        }
        if bubble.state == BubbleState::Idle && bubble.slot < limit {
            let budget: &mut f32 = match bubble.kind { // primitive-ok: 端数の持ち越し
                BubbleKind::Trail => &mut carry.0,
                BubbleKind::Cavitation => &mut carry.1,
            };
            if let (true, Some(origin)) = (*budget >= 1.0, stern) {
                *budget -= 1.0;
                *counter = counter.wrapping_add(1);
                let seed: u32 = *counter; // primitive-ok: 乱数の種
                let (spread, velocity, life, size): (Vec3, Vec3, f32, f32) = match bubble.kind { // primitive-ok: 計算の途中
                    // スクリューの直後から細かい泡が後ろへ噴き出し、減速しながらゆっくり浮いて散る。
                    BubbleKind::Trail => (
                        sideways * (hash01(seed, 1) - 0.5) * 2.4 + Vec3::Y * (hash01(seed, 2) - 0.5) * 2.4,
                        -heading * (1.5 + hash01(seed, 4) * 2.0)
                            + sideways * (hash01(seed, 5) - 0.5) * 0.8
                            + Vec3::Y * (0.25 + hash01(seed, 6) * 0.35),
                        3.0 + hash01(seed, 7) * 4.0,
                        0.04 + hash01(seed, 8) * hash01(seed, 9) * 0.2,
                    ),
                    BubbleKind::Cavitation => {
                        let angle: f32 = hash01(seed, 3) * std::f32::consts::TAU; // primitive-ok: 計算の途中
                        (
                            (sideways * angle.cos() + Vec3::Y * angle.sin()) * TIP_VORTEX_RADIUS_M,
                            Vec3::new(0.0, CAVITATION_RISE_MPS, 0.0) - heading * 0.8,
                            CAVITATION_LIFE_S,
                            0.1,
                        )
                    }
                };
                let start: Vec3 = origin + spread;
                if start.y < 0.0 {
                    bubble.state = BubbleState::Rising { position: start, velocity, age: 0.0, life, size };
                }
            }
        }
        match bubble.state {
            BubbleState::Idle => {
                visibility.set_if_neq(Visibility::Hidden);
            }
            BubbleState::Rising { position, age, life, size, .. } => {
                transform.translation = position;
                // 終わりに向けて縮み、消えるときに急に消えない。
                transform.scale = Vec3::splat(size * (1.0 - (age / life).powi(2)).max(0.05));
                visibility.set_if_neq(Visibility::Inherited);
            }
        }
    }
    // 持ち越しが際限なく溜まらないよう、発生できる最大の 1 フレーム分に抑える。
    carry.0 = carry.0.min(8.0);
    carry.1 = carry.1.min(8.0);
}
